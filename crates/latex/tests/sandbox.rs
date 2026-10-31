//! The sandbox helper (`ant-latex sandbox …`) run for real, with the shell
//! standing in for Tectonic: what it may and may not touch, and its CPU
//! limit. Then, only where Tectonic and a bundle are set up
//! (`LATEX_TECTONIC`, `LATEX_BUNDLE`, as in the container), whole compiles.
//!
//! Skipped (with a note) on kernels without Landlock.

#![cfg(target_os = "linux")]

use std::{
    path::{Path, PathBuf},
    process::{Command, Output},
    time::{Duration, Instant},
};

const BIN: &str = env!("CARGO_BIN_EXE_ant-latex");

fn landlock_works() -> bool {
    let check = Command::new(BIN).args(["sandbox", "--check"]).output().unwrap();
    if !check.status.success() {
        eprintln!("skipping: no Landlock here ({})", String::from_utf8_lossy(&check.stdout).trim());
    }
    check.status.success()
}

/// Where a shell and its libraries may live, to run it in the sandbox.
fn system() -> Vec<PathBuf> {
    ["/bin", "/usr", "/lib", "/lib64", "/nix/store", "/etc/ld.so.cache"]
        .iter()
        .map(PathBuf::from)
        .filter(|path| path.exists())
        .collect()
}

fn sandboxed(read: &[&Path], write: &[&Path], cpu: u64, script: &str) -> Output {
    let mut command = Command::new(BIN);
    command.arg("sandbox");
    for path in read {
        command.arg("--read").arg(path);
    }
    for path in write.iter().copied().chain([Path::new("/dev/null")]) {
        command.arg("--write").arg(path);
    }
    for path in system() {
        command.arg("--exec").arg(path);
    }
    command.args(["--cpu", &cpu.to_string(), "--memory", "512", "--file", "16", "--", "/bin/sh", "-c", script]);
    command.output().unwrap()
}

#[test]
fn only_reaches_what_it_is_given() {
    if !landlock_works() {
        return;
    }
    let allowed = tempfile::tempdir().unwrap();
    let readable = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(readable.path().join("in.txt"), "hello\n").unwrap();
    std::fs::write(outside.path().join("secret.txt"), "s3cret\n").unwrap();

    let script = format!(
        r#"read -r a < {readable}/in.txt && echo "in: $a"
read -r b < {outside}/secret.txt && echo "secret: $b"
echo ok > {allowed}/out.txt
echo no > {outside}/planted.txt
echo no > {readable}/planted.txt
true"#,
        allowed = allowed.path().display(),
        readable = readable.path().display(),
        outside = outside.path().display(),
    );
    let output = sandboxed(&[readable.path()], &[allowed.path()], 5, &script);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{output:?}");
    assert!(stdout.contains("in: hello"), "{stdout}");
    assert!(!stdout.contains("s3cret"), "read a file outside the sandbox: {stdout}");
    assert_eq!(std::fs::read_to_string(allowed.path().join("out.txt")).unwrap(), "ok\n");
    assert!(!outside.path().join("planted.txt").exists(), "wrote outside the sandbox");
    assert!(!readable.path().join("planted.txt").exists(), "wrote to a read-only folder");
}

#[test]
fn cannot_connect_over_tcp() {
    if !landlock_works() {
        return;
    }
    let check = Command::new(BIN).args(["sandbox", "--check"]).output().unwrap();
    let bash = Command::new("/bin/sh").args(["-c", "echo $BASH_VERSION"]).output().unwrap();
    if String::from_utf8_lossy(&check.stdout).trim() != "fully enforced" || bash.stdout.trim_ascii().is_empty() {
        eprintln!("skipping: needs Landlock's network rules (Linux 6.7+) and bash as /bin/sh");
        return;
    }
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let script = format!("exec 3<>/dev/tcp/127.0.0.1/{port} && echo connected");
    // The same script outside the sandbox does connect.
    let plain = Command::new("/bin/sh").args(["-c", &script]).output().unwrap();
    assert!(String::from_utf8_lossy(&plain.stdout).contains("connected"));
    let output = sandboxed(&[], &[], 5, &script);
    assert!(!String::from_utf8_lossy(&output.stdout).contains("connected"), "{output:?}");
}

#[test]
fn stops_at_its_cpu_limit() {
    if !landlock_works() {
        return;
    }
    let started = Instant::now();
    let output = sandboxed(&[], &[], 1, "while :; do :; done");
    assert!(!output.status.success());
    assert!(started.elapsed() < Duration::from_secs(10), "ran for {:?}", started.elapsed());
}

#[test]
fn refuses_a_relative_program() {
    let output = Command::new(BIN).args(["sandbox", "--", "sh", "-c", "true"]).output().unwrap();
    assert_eq!(output.status.code(), Some(125));
}

/// A whole compile with Tectonic; only where it's set up.
#[test]
fn compiles_a_document_with_tectonic() {
    if std::env::var_os("LATEX_TECTONIC").is_none() || std::env::var_os("LATEX_BUNDLE").is_none() {
        eprintln!("skipping: set LATEX_TECTONIC and LATEX_BUNDLE to compile with Tectonic");
        return;
    }
    if !landlock_works() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let compile = |name: &str, request: serde_json::Value| -> serde_json::Value {
        let path = dir.path().join(name);
        std::fs::write(&path, request.to_string()).unwrap();
        let output = Command::new(BIN)
            .arg("compile")
            .arg(&path)
            .env("LATEX_CACHE", dir.path().join("cache"))
            .env("LATEX_WORK", dir.path().join("work"))
            .env("LATEX_TIMEOUT", "120")
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        serde_json::from_slice(&output.stdout).unwrap()
    };

    let good = compile(
        "good.json",
        serde_json::json!({
            "main": "main.tex",
            "files": [
                {"path": "main.tex", "contents": {"text": "\\documentclass{article}\n\\usepackage{amsmath}\n\\begin{document}\n\\input{chapters/intro}\nSee~\\cite{knuth}.\n\\bibliographystyle{plain}\n\\bibliography{refs}\n\\end{document}\n"}},
                {"path": "chapters/intro.tex", "contents": {"text": "\\section{Intro}\n$$\\sum_{i=1}^n i = \\frac{n(n+1)}{2}$$\n"}},
                {"path": "refs.bib", "contents": {"text": "@book{knuth, author={Donald Knuth}, title={The TeXbook}, year={1984}, publisher={Addison-Wesley}}\n"}}
            ],
            "synctex": true
        }),
    );
    assert_eq!(good["status"], "success", "{good:#}");
    assert!(good["pdf"].as_str().is_some_and(|pdf| pdf.starts_with("JVBER")), "no PDF");
    assert!(good["synctex"].is_string());

    let bad = compile(
        "bad.json",
        serde_json::json!({
            "main": "main.tex",
            "files": [
                {"path": "main.tex", "contents": {"text": "\\documentclass{article}\n\\begin{document}\n\\input{chapters/intro}\n\\end{document}\n"}},
                {"path": "chapters/intro.tex", "contents": {"text": "Fine.\n\n\\undefinedthing\n"}}
            ]
        }),
    );
    assert_eq!(bad["status"], "failed", "{bad:#}");
    let first = &bad["diagnostics"][0];
    assert_eq!(first["file"], "chapters/intro.tex", "{bad:#}");
    assert_eq!(first["line"], 3, "{bad:#}");

    // Shell escape and reading outside the project both fail.
    let escape = compile(
        "escape.json",
        serde_json::json!({
            "main": "main.tex",
            "files": [{"path": "main.tex", "contents": {"text": "\\documentclass{article}\n\\begin{document}\n\\immediate\\write18{touch /tmp/ant-latex-pwned}\n\\input{/etc/passwd}\n\\end{document}\n"}}]
        }),
    );
    assert!(!Path::new("/tmp/ant-latex-pwned").exists(), "{escape:#}");
    assert!(!escape["log"].as_str().unwrap_or_default().contains("root:x:0"), "{escape:#}");
}
