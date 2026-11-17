//! Running one program under a sandbox: `ant-latex sandbox …`, a helper
//! mode of this same binary that the service starts for each compile.
//!
//! The helper is a fresh single-threaded process, so it can restrict itself
//! safely before turning into the program (`exec`):
//!
//! - **Resource limits** (`setrlimit`): CPU seconds, address space, the
//!   largest file it may write, a few open files, no core dumps. The service
//!   also kills it after a wall-clock timeout (`compile`).
//! - **Landlock**: the only files it may touch are those named with
//!   `--read`, `--write` and `--exec`; everything else on the filesystem is
//!   off limits, including the service's own. Required: the helper fails if
//!   the kernel can't enforce it. Where the kernel can (Linux 6.7+), TCP is
//!   off too, and (6.12+) signals and abstract sockets outside the sandbox.
//!   The container's network is the main guard there: it only reaches the
//!   app (docs/guides/latex.md).
//! - `no_new_privs`, and it dies with the service (`PR_SET_PDEATHSIG`).
//!
//! The service clears the environment and passes only what the program
//! needs.

use std::{ffi::OsString, path::PathBuf};

/// What one sandboxed run may use.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Spec {
    /// Read only, with everything beneath (files or folders).
    pub read: Vec<PathBuf>,
    /// Read and write, with everything beneath.
    pub write: Vec<PathBuf>,
    /// Programs it may run (and read).
    pub exec: Vec<PathBuf>,
    pub limits: Limits,
    /// What to run: an absolute path, one of `exec`.
    pub program: PathBuf,
    pub args: Vec<OsString>,
    /// The service's pid, taken before it started the helper: if the
    /// helper's parent isn't this once it has asked to die with it, the
    /// service died first and the helper stops.
    pub parent: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limits {
    pub cpu_secs: u64,
    pub memory_mb: u64,
    /// The largest file it may write.
    pub file_mb: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self { cpu_secs: 60, memory_mb: 2048, file_mb: 128 }
    }
}

impl Spec {
    /// The helper's arguments, after `sandbox`.
    pub fn to_args(&self) -> Vec<OsString> {
        let mut args = Vec::new();
        for (flag, paths) in [("--read", &self.read), ("--write", &self.write), ("--exec", &self.exec)] {
            for path in paths {
                args.push(flag.into());
                args.push(path.into());
            }
        }
        for (flag, value) in
            [("--cpu", self.limits.cpu_secs), ("--memory", self.limits.memory_mb), ("--file", self.limits.file_mb)]
        {
            args.push(flag.into());
            args.push(value.to_string().into());
        }
        if let Some(parent) = self.parent {
            args.push("--parent".into());
            args.push(parent.to_string().into());
        }
        args.push("--".into());
        args.push(self.program.clone().into());
        args.extend(self.args.iter().cloned());
        args
    }

    pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Self, String> {
        let mut spec = Spec::default();
        let mut args = args.into_iter();
        while let Some(flag) = args.next() {
            let flag = flag.to_str().ok_or("a flag that isn't UTF-8")?.to_owned();
            if flag == "--" {
                spec.program = args.next().ok_or("no program after --")?.into();
                spec.args = args.collect();
                if !spec.program.is_absolute() {
                    return Err("the program must be an absolute path".into());
                }
                return Ok(spec);
            }
            let value = args.next().ok_or_else(|| format!("{flag} needs a value"))?;
            let number = || -> Result<u64, String> {
                value.to_str().and_then(|v| v.parse().ok()).ok_or_else(|| format!("{flag} needs a number"))
            };
            let pid = || -> Result<u32, String> {
                value.to_str().and_then(|v| v.parse().ok()).ok_or_else(|| format!("{flag} needs a pid"))
            };
            match flag.as_str() {
                "--read" => spec.read.push(value.into()),
                "--write" => spec.write.push(value.into()),
                "--exec" => spec.exec.push(value.into()),
                "--cpu" => spec.limits.cpu_secs = number()?,
                "--memory" => spec.limits.memory_mb = number()?,
                "--file" => spec.limits.file_mb = number()?,
                "--parent" => spec.parent = Some(pid()?),
                _ => return Err(format!("unknown flag {flag}")),
            }
        }
        Err("no -- and program".into())
    }
}

/// `ant-latex sandbox <spec>`: restricts this process and runs the program.
/// Only returns (exits) on failure, with status 125 and the reason on
/// stderr.
pub fn main(args: impl IntoIterator<Item = OsString>) -> ! {
    let result = Spec::parse(args).and_then(|spec| imp::run(&spec));
    // `run` only comes back on failure.
    let err = match result {
        Ok(never) => match never {},
        Err(err) => err,
    };
    eprintln!("ant-latex sandbox: {err}");
    std::process::exit(125)
}

/// `ant-latex sandbox --check`: restricts this process as a compile would
/// (nothing allowed) and prints how much of it the kernel enforces.
pub fn check() -> ! {
    match imp::restrict(&Spec::default()) {
        Ok(status) => {
            println!("{status}");
            std::process::exit(0)
        }
        Err(err) => {
            println!("{err}");
            std::process::exit(1)
        }
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use std::{convert::Infallible, os::unix::process::CommandExt, process::Command};

    use landlock::{
        ABI, Access, AccessFs, AccessNet, CompatLevel, Compatible, Ruleset, RulesetAttr, RulesetCreatedAttr,
        RulesetStatus, Scope, path_beneath_rules,
    };

    use super::Spec;

    /// The newest Landlock this asks for; older kernels get what they have
    /// (the filesystem part is required, see `restrict`).
    const ABI_WANTED: ABI = ABI::V6;
    const MB: u64 = 1024 * 1024;

    pub fn run(spec: &Spec) -> Result<Infallible, String> {
        limit(spec)?;
        restrict(spec)?;
        // Only returns on failure.
        Err(format!("couldn't run {}: {}", spec.program.display(), Command::new(&spec.program).args(&spec.args).exec()))
    }

    fn limit(spec: &Spec) -> Result<(), String> {
        let limits = spec.limits;
        let set = |resource, soft: u64, hard: u64, name: &str| {
            let limit = libc::rlimit { rlim_cur: soft as libc::rlim_t, rlim_max: hard as libc::rlim_t };
            // SAFETY: `limit` is a fully initialised `rlimit` on the stack
            // that outlives the call, and setrlimit only reads it; an
            // unknown resource or a bad value is an error return, not UB.
            if unsafe { libc::setrlimit(resource, &limit) } == 0 {
                Ok(())
            } else {
                Err(format!("couldn't limit {name}: {}", std::io::Error::last_os_error()))
            }
        };
        // SIGXCPU at the soft limit, SIGKILL a second later.
        set(libc::RLIMIT_CPU, limits.cpu_secs, limits.cpu_secs.saturating_add(1), "CPU time")?;
        let memory = limits.memory_mb.saturating_mul(MB);
        set(libc::RLIMIT_AS, memory, memory, "memory")?;
        let file = limits.file_mb.saturating_mul(MB);
        set(libc::RLIMIT_FSIZE, file, file, "file size")?;
        set(libc::RLIMIT_CORE, 0, 0, "core dumps")?;
        set(libc::RLIMIT_NOFILE, 256, 256, "open files")?;
        // Die with the service.
        // SAFETY: prctl is variadic, and PR_SET_PDEATHSIG reads exactly one
        // more argument, an unsigned long signal number, which is what's
        // passed; it touches no memory of ours.
        if unsafe { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL as libc::c_ulong) } != 0 {
            return Err(format!("couldn't set the parent-death signal: {}", std::io::Error::last_os_error()));
        }
        // The service may have died before that took: then this process
        // was handed to another parent and the signal will never come.
        if let Some(parent) = spec.parent
            && std::os::unix::process::parent_id() != parent
        {
            return Err("the service is gone".into());
        }
        Ok(())
    }

    /// Applies Landlock to this process; says how much of it the kernel
    /// enforces.
    pub fn restrict(spec: &Spec) -> Result<String, String> {
        let err = |err: landlock::RulesetError| format!("Landlock: {err}");
        let read = AccessFs::ReadFile | AccessFs::ReadDir;
        let exec = AccessFs::Execute | AccessFs::ReadFile;
        let all = AccessFs::from_all(ABI_WANTED);
        let status = Ruleset::default()
            // The filesystem rules of the first Landlock (Linux 5.13) are a
            // must; without them there's no sandbox to speak of.
            .set_compatibility(CompatLevel::HardRequirement)
            .handle_access(AccessFs::from_all(ABI::V1))
            .map_err(err)?
            // The rest as the kernel allows: truncating, ioctl on devices,
            // TCP, signals and abstract sockets outside the sandbox.
            .set_compatibility(CompatLevel::BestEffort)
            .handle_access(all)
            .map_err(err)?
            .handle_access(AccessNet::from_all(ABI_WANTED))
            .map_err(err)?
            .scope(Scope::from_all(ABI_WANTED))
            .map_err(err)?
            .create()
            .map_err(err)?
            .add_rules(path_beneath_rules(&spec.read, read))
            .map_err(err)?
            .add_rules(path_beneath_rules(&spec.exec, exec))
            .map_err(err)?
            .add_rules(path_beneath_rules(&spec.write, all))
            .map_err(err)?
            .restrict_self()
            .map_err(err)?;
        if !status.no_new_privs {
            return Err("couldn't set no_new_privs".into());
        }
        Ok(match status.ruleset {
            RulesetStatus::FullyEnforced => "fully enforced".into(),
            RulesetStatus::PartiallyEnforced => {
                format!(
                    "partly enforced (files yes; Landlock {:?}, so not all of network and signals)",
                    status.landlock
                )
            }
            RulesetStatus::NotEnforced => return Err("Landlock isn't enforced".into()),
        })
    }
}

#[cfg(not(target_os = "linux"))]
mod imp {
    use std::convert::Infallible;

    use super::Spec;

    pub fn run(_: &Spec) -> Result<Infallible, String> {
        Err("the sandbox needs Linux (Landlock)".into())
    }

    pub fn restrict(_: &Spec) -> Result<String, String> {
        Err("the sandbox needs Linux (Landlock)".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spec_round_trips_through_arguments() {
        let spec = Spec {
            read: vec!["/bundle".into(), "/job/src".into()],
            write: vec!["/job/out".into()],
            exec: vec!["/usr/bin/tectonic".into()],
            limits: Limits { cpu_secs: 5, memory_mb: 100, file_mb: 7 },
            program: "/usr/bin/tectonic".into(),
            args: vec!["-X".into(), "compile".into(), "--weird -- arg".into()],
            parent: Some(42),
        };
        assert_eq!(Spec::parse(spec.to_args()), Ok(spec));
    }

    #[test]
    fn spec_needs_an_absolute_program() {
        assert!(Spec::parse(["--".into(), "tectonic".into()]).is_err());
        assert!(Spec::parse(["--read".into()]).is_err());
        assert!(Spec::parse(["--cpu".into(), "lots".into(), "--".into(), "/bin/true".into()]).is_err());
        assert!(Spec::parse(["--parent".into(), "-1".into(), "--".into(), "/bin/true".into()]).is_err());
    }
}
