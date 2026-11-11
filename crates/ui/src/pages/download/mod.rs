//! Getting the desktop app (`/download`), linked from the footer: macOS
//! (Apple silicon), Windows and Linux.
//!
//! The top of the page is for the visitor's own computer: once the page
//! is running in their browser, it reads what the browser says it runs on
//! (`detect`) and offers that download ("Download for Linux"). Until then,
//! and where it can't tell, it offers Mac, Windows and Linux. Below is a card
//! for every platform, each with its logo (`logos`).
//!
//! The files live in the public `Rotomodo/sandhouse-releases` repo's GitHub
//! releases, put there by `.github/workflows/release-apps.yml`. The links
//! use `releases/latest/download/<name>`, which always fetches the newest
//! release, so every release must use the same file names: the ones below,
//! which the workflow's `dist/` step also uses (a test checks they agree).
//! The Nix flake (`Rotomodo/sandhouse-nix-flake`) pins its own release.

pub(super) mod logos;

use dioxus::prelude::*;
use logos::{Logo, OsLogo};

use crate::{
    Route, address,
    components::{Footer, LOGO, PageMeta, TopBar},
    keyed,
};

const RELEASES: &str = "https://github.com/Rotomodo/sandhouse-releases/releases";
const FLAKE_REPO: &str = "https://github.com/Rotomodo/sandhouse-nix-flake";

const WINDOWS_SETUP: &str = "SandHouse-windows-x64-setup.exe";
const WINDOWS_MSI: &str = "SandHouse-windows-x64.msi";
const LINUX_DEB: &str = "sandhouse-linux-amd64.deb";
const LINUX_RPM: &str = "sandhouse-linux-x86_64.rpm";
const LINUX_APPIMAGE: &str = "SandHouse-linux-x86_64.AppImage";
const MAC_DMG: &str = "SandHouse-macos-arm64.dmg";

/// The newest release's copy of `file`.
fn latest(file: &str) -> String {
    format!("{RELEASES}/latest/download/{file}")
}

/// What the visitor's browser says it runs on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum System {
    Windows,
    Mac,
    Linux(Distro),
    /// A phone or tablet: no desktop app to install.
    Mobile,
    /// ChromeOS, a BSD, or a browser that won't say.
    Other,
}

/// The kind of Linux, where the browser gives it away (some put "Ubuntu"
/// or "Fedora" in their user agent; most don't).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Distro {
    Debian,
    Fedora,
    Unknown,
}

/// `platform` is `navigator.userAgentData.platform` (Chromium only, ""
/// elsewhere), `agent` the user agent, `touch_points` its
/// `navigator.maxTouchPoints`: iPads say they're Macs, but Macs have no
/// touch screen.
fn detect(platform: &str, agent: &str, touch_points: u32) -> System {
    let platform = platform.to_ascii_lowercase();
    let agent = agent.to_ascii_lowercase();
    let says = |word: &str| platform.contains(word) || agent.contains(word);
    if says("android") || says("iphone") || says("ipad") || platform == "ios" {
        System::Mobile
    } else if says("windows") {
        System::Windows
    } else if platform == "macos" || agent.contains("macintosh") || agent.contains("mac os x") {
        if touch_points > 1 { System::Mobile } else { System::Mac }
    } else if says("cros") || platform == "chrome os" {
        System::Other
    } else if says("linux") || agent.contains("x11") {
        let distro = if ["ubuntu", "debian", "mint"].iter().any(|d| agent.contains(d)) {
            Distro::Debian
        } else if ["fedora", "red hat", "suse"].iter().any(|d| agent.contains(d)) {
            Distro::Fedora
        } else {
            Distro::Unknown
        };
        System::Linux(distro)
    } else {
        System::Other
    }
}

/// Asks the browser what it runs on. Only in the browser: the server's
/// render and a failed call leave the page at `System::Other`.
async fn this_system() -> System {
    let read = document::eval(
        "return [navigator.userAgentData?.platform || '', navigator.userAgent || '', navigator.maxTouchPoints || 0];",
    )
    .join::<(String, String, u32)>()
    .await;
    match read {
        Ok((platform, agent, touch_points)) => detect(&platform, &agent, touch_points),
        Err(_) => System::Other,
    }
}

/// One way to get the app: a card in the list, and what the top of the
/// page offers when it's the visitor's.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Package {
    Windows,
    Deb,
    Rpm,
    Nix,
    AppImage,
    Mac,
}

impl Package {
    const ALL: [Package; 6] =
        [Package::Windows, Package::Deb, Package::Rpm, Package::Nix, Package::AppImage, Package::Mac];

    /// The card's id, for `/download#…` links.
    fn id(self) -> &'static str {
        match self {
            Package::Windows => "windows",
            Package::Deb => "debian",
            Package::Rpm => "fedora",
            Package::Nix => "nix",
            Package::AppImage => "appimage",
            Package::Mac => "macos",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Package::Windows => "Windows",
            Package::Deb => "Debian & Ubuntu",
            Package::Rpm => "Fedora & openSUSE",
            Package::Nix => "NixOS & Nix",
            Package::AppImage => "Arch & any Linux",
            Package::Mac => "macOS",
        }
    }

    fn logos(self) -> &'static [Logo] {
        match self {
            Package::Windows => &[Logo::Windows],
            Package::Deb => &[Logo::Debian, Logo::Ubuntu],
            Package::Rpm => &[Logo::Fedora, Logo::OpenSuse],
            Package::Nix => &[Logo::Nix],
            Package::AppImage => &[Logo::Arch, Logo::Tux],
            Package::Mac => &[Logo::Apple],
        }
    }

    /// What it runs on, under the title.
    fn needs(self) -> &'static str {
        match self {
            Package::Windows => "Windows 10 or 11, 64-bit",
            Package::Deb => "Also Mint and Pop!_OS · .deb",
            Package::Rpm => "Also RHEL · .rpm",
            Package::Nix => "A flake, x86_64",
            Package::AppImage => "One file, any distribution",
            // Browsers on every Mac say "Intel", so the page can't tell;
            // the card says it instead.
            Package::Mac => "macOS 13 or later, Apple silicon",
        }
    }

    /// The file its main button downloads; the flake has none.
    fn file(self) -> Option<&'static str> {
        match self {
            Package::Windows => Some(WINDOWS_SETUP),
            Package::Deb => Some(LINUX_DEB),
            Package::Rpm => Some(LINUX_RPM),
            Package::AppImage => Some(LINUX_APPIMAGE),
            Package::Mac => Some(MAC_DMG),
            Package::Nix => None,
        }
    }

    /// The card's main button.
    fn button(self) -> &'static str {
        match self {
            Package::Windows => "Download for Windows",
            Package::Deb => "Download .deb",
            Package::Rpm => "Download .rpm",
            Package::AppImage => "Download AppImage",
            Package::Mac => "Download for Mac",
            Package::Nix => "",
        }
    }

    /// Whether it's what `system` should get.
    fn suits(self, system: System) -> bool {
        system.pick() == Some(self)
    }
}

impl System {
    /// The download the top of the page offers: for Linux, the package
    /// the distribution takes if the browser named it, else the AppImage,
    /// which runs anywhere. None where there's nothing to install yet.
    fn pick(self) -> Option<Package> {
        match self {
            System::Windows => Some(Package::Windows),
            System::Linux(Distro::Debian) => Some(Package::Deb),
            System::Linux(Distro::Fedora) => Some(Package::Rpm),
            System::Linux(Distro::Unknown) => Some(Package::AppImage),
            System::Mac => Some(Package::Mac),
            System::Mobile | System::Other => None,
        }
    }

    /// "Linux", in "Download for Linux".
    fn name(self) -> &'static str {
        match self {
            System::Windows => "Windows",
            System::Mac => "Mac",
            System::Linux(_) => "Linux",
            System::Mobile | System::Other => "",
        }
    }

    fn logo(self) -> Option<Logo> {
        match self {
            System::Windows => Some(Logo::Windows),
            System::Mac => Some(Logo::Apple),
            System::Linux(Distro::Debian) => Some(Logo::Debian),
            System::Linux(Distro::Fedora) => Some(Logo::Fedora),
            System::Linux(Distro::Unknown) => Some(Logo::Tux),
            System::Mobile | System::Other => None,
        }
    }
}

#[component]
pub fn Download() -> Element {
    let mut system = use_signal(|| System::Other);
    use_effect(move || {
        spawn(async move { system.set(this_system().await) });
    });
    let system = system();

    rsx! {
        PageMeta {
            title: "Get the app · SandHouse",
            description: "Download SandHouse for Mac, Windows and Linux: a .dmg, .exe and .msi installers, .deb, .rpm, AppImage and a Nix flake.",
            path: address(&Route::Download {}),
        }
        TopBar {}
        main { class: "download-page look-glass",
            section { class: "download-hero",
                // A fresh copy, and its fade-in, when the system is known.
                {keyed(rsx! { Hero { key: "{system:?}", system } })}
                Orbit { system }
            }

            section { class: "download-all", id: "platforms", "aria-labelledby": "download-all",
                h2 { id: "download-all", "Every platform" }
                p { class: "download-all-intro",
                    "The same SandHouse as the website, in a window of its own that keeps you signed in. "
                    "It's free, and everything you do in it is on the website too."
                }
                div { class: "download-grid",
                    for package in Package::ALL {
                        PlatformCard { package, yours: package.suits(system) }
                    }
                }
                p { class: "download-foot",
                    "Earlier versions and checksums for every file are on "
                    a { href: RELEASES, "the releases page" }
                    "."
                }
            }
        }
        Footer {}
    }
}

/// The big button for the visitor's own system, and what to do once the
/// file is downloading.
#[component]
fn Hero(system: System) -> Element {
    let mut started = use_signal(|| false);

    let body = match system.pick() {
        Some(package) => {
            let file = package.file().unwrap_or_default();
            rsx! {
                h1 { "Download SandHouse for {system.name()}" }
                p { class: "download-hero-lede",
                    "Your boards, chats and notes in a window of their own. Free, and signed in for good."
                }
                div { class: "download-hero-actions",
                    a {
                        class: "button button-primary button-big",
                        href: latest(file),
                        onclick: move |_| started.set(true),
                        svg {
                            class: "download-arrow",
                            width: "20",
                            height: "20",
                            view_box: "0 0 20 20",
                            fill: "none",
                            stroke: "currentColor",
                            stroke_width: "1.8",
                            stroke_linecap: "round",
                            stroke_linejoin: "round",
                            "aria-hidden": "true",
                            path { d: "M10 3.5v9M6 9l4 4 4-4M4 16.5h12" }
                        }
                        "Download for {system.name()}"
                    }
                    span { class: "download-hero-file", "{file}" }
                }
                if let System::Linux(_) = system {
                    nav { class: "download-distros", "aria-label": "Other Linux packages",
                        span { "Or for your distribution:" }
                        for other in [Package::Deb, Package::Rpm, Package::Nix, Package::AppImage] {
                            if other != package {
                                a { class: "download-distro", href: "#{other.id()}",
                                    OsLogo { logo: other.logos()[0], size: 18 }
                                    "{other.title()}"
                                }
                            }
                        }
                    }
                }
                if started() {
                    div { class: "download-next", role: "status",
                        h2 { "Your download is starting" }
                        Steps { package }
                    }
                }
            }
        }
        None => rsx! {
            h1 { "Get the SandHouse app" }
            p { class: "download-hero-lede",
                if system == System::Mobile {
                    "The app is for Mac, Windows and Linux computers. On your phone, SandHouse works in your browser."
                } else {
                    "Your boards, chats and notes in a window of their own. Free, for Mac, Windows and Linux."
                }
            }
            div { class: "download-hero-actions",
                if system == System::Mobile {
                    Link { class: "button button-primary button-big", to: Route::discover(), "Open SandHouse" }
                } else {
                    a { class: "button button-primary button-big", href: "#macos",
                        OsLogo { logo: Logo::Apple, size: 18 }
                        "Mac"
                    }
                    a { class: "button button-primary button-big", href: "#windows",
                        OsLogo { logo: Logo::Windows, size: 18 }
                        "Windows"
                    }
                    a { class: "button button-primary button-big", href: "#debian",
                        OsLogo { logo: Logo::Tux, size: 18 }
                        "Linux"
                    }
                }
            }
        },
    };

    rsx! {
        div { class: "download-hero-copy",
            {body}
            a { class: "download-more", href: "#platforms",
                "See every platform"
                span { class: "download-more-arrow", "aria-hidden": "true", "↓" }
            }
        }
    }
}

/// The ant with the platforms' logos circling it; the visitor's own logo
/// is lifted out of the ring.
#[component]
fn Orbit(system: System) -> Element {
    let yours = system.logo();
    let count = Logo::ALL.len();
    rsx! {
        div { class: "download-orbit", "aria-hidden": "true",
            div { class: "download-orbit-ring",
                for (i, logo) in Logo::ALL.into_iter().enumerate() {
                    span {
                        class: if Some(logo) == yours { "download-orbit-logo is-yours" } else { "download-orbit-logo" },
                        style: "--angle: {i * 360 / count}deg;",
                        span { class: "download-orbit-spin", OsLogo { logo, size: 26 } }
                    }
                }
            }
            div { class: "download-orbit-center",
                span {
                    class: "download-orbit-ant",
                    style: "-webkit-mask-image: url({LOGO}); mask-image: url({LOGO});",
                }
            }
        }
    }
}

#[component]
fn PlatformCard(package: Package, yours: bool) -> Element {
    let id = package.id();
    let heading = format!("download-{id}");
    rsx! {
        article {
            class: if yours { "download-card is-yours" } else { "download-card" },
            id,
            "aria-labelledby": "{heading}",
            div { class: "download-card-head",
                div { class: "download-card-logos",
                    for logo in package.logos() {
                        span { class: "download-card-logo", OsLogo { logo: *logo, size: 30 } }
                    }
                }
                if yours {
                    span { class: "download-yours", "Your system" }
                }
            }
            h3 { id: "{heading}", "{package.title()}" }
            p { class: "download-needs", "{package.needs()}" }
            if let Some(file) = package.file() {
                div { class: "download-actions",
                    a { class: "button button-primary", href: latest(file), "{package.button()}" }
                    if package == Package::Windows {
                        a { class: "button button-ghost", href: latest(WINDOWS_MSI), ".msi" }
                    }
                }
            }
            Steps { package }
        }
    }
}

/// How to install `package` once it's downloaded.
#[component]
fn Steps(package: Package) -> Element {
    match package {
        Package::Windows => rsx! {
            p { class: "download-then", "Open the installer, and SandHouse is in your Start menu." }
            // Signed, but a new certificate has to earn SmartScreen's trust
            // over many downloads, so the warning can still show for a
            // while (docs/guides/native-apps.md, "Signing the Windows app").
            p { class: "download-note",
                "The installer is signed. If Windows still says it protected your PC, choose "
                strong { "More info" }
                ", check the publisher, then "
                strong { "Run anyway" }
                ". The .msi is for managed installs."
            }
        },
        Package::Deb => rsx! {
            p { class: "download-then", "Then, in the folder you saved it to:" }
            Command { text: format!("sudo apt install ./{LINUX_DEB}") }
            Keyring {}
        },
        Package::Rpm => rsx! {
            p { class: "download-then", "Then, in the folder you saved it to:" }
            Command { text: format!("sudo dnf install ./{LINUX_RPM}") }
            p { class: "download-then",
                "On openSUSE, use "
                code { "sudo zypper install" }
                " instead."
            }
            Keyring {}
        },
        Package::Nix => rsx! {
            p { class: "download-then", "Try it without installing:" }
            Command { text: "nix run github:Rotomodo/sandhouse-nix-flake".to_owned() }
            p { class: "download-then",
                "To keep it, add the flake to your configuration or Home Manager; "
                a { href: FLAKE_REPO, "its README" }
                " shows how."
            }
        },
        Package::AppImage => rsx! {
            p { class: "download-then", "Nothing to install. Make it runnable, then open it:" }
            Command { text: format!("chmod +x {LINUX_APPIMAGE}\n./{LINUX_APPIMAGE}") }
            p { class: "download-then",
                "If it doesn't open, install WebKitGTK 4.1 first. On Arch: "
                code { "sudo pacman -S webkit2gtk-4.1" }
            }
            Keyring {}
        },
        Package::Mac => rsx! {
            p { class: "download-then",
                "Open the .dmg and drag SandHouse to Applications. It updates itself from then on."
            }
            p { class: "download-note",
                "For Macs with Apple silicon (M1 or later). On an Intel Mac, SandHouse works in Safari "
                "or any other browser."
            }
        },
    }
}

/// Linux sign-in is kept in the desktop's keyring.
#[component]
fn Keyring() -> Element {
    rsx! {
        p { class: "download-note",
            "Signing in is remembered through your desktop's keyring (GNOME Keyring or KWallet). "
            "Without one, the app asks you to sign in each time it starts."
        }
    }
}

/// A command to paste into a terminal, with a button that copies it.
#[component]
fn Command(text: String) -> Element {
    let mut copied = use_signal(|| false);
    let to_copy = text.clone();
    rsx! {
        div { class: "download-command",
            pre { code { "{text}" } }
            button {
                class: "download-copy",
                r#type: "button",
                onclick: move |_| {
                    let text = to_copy.clone();
                    async move {
                        let js = format!("await navigator.clipboard.writeText({text:?}); return true;");
                        if document::eval(&js).join::<bool>().await.is_ok() {
                            copied.set(true);
                            crate::sleep(1500).await;
                            copied.set(false);
                        }
                    }
                },
                if copied() { "Copied" } else { "Copy" }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The workflow that makes a release names its files as this page
    /// links to them (the Mac's in the script it runs); a rename on one
    /// side only would break the buttons.
    #[test]
    fn the_release_workflow_uses_these_file_names() {
        let workflow = include_str!("../../../../../.github/workflows/release-apps.yml");
        for name in [WINDOWS_SETUP, WINDOWS_MSI, LINUX_DEB, LINUX_RPM, LINUX_APPIMAGE] {
            assert!(workflow.contains(name), "release-apps.yml doesn't make {name}");
        }
        let mac = include_str!("../../../../../build/macos/release.sh");
        assert!(mac.contains(MAC_DMG), "build/macos/release.sh doesn't make {MAC_DMG}");
        assert!(workflow.contains("build/macos/release.sh"), "release-apps.yml doesn't run release.sh");
    }

    #[test]
    fn it_tells_systems_apart_by_their_browsers() {
        let cases = [
            ("Windows", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/130.0", 0, System::Windows),
            ("", "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:132.0) Gecko/20100101 Firefox/132.0", 0, System::Windows),
            ("", "Mozilla/5.0 (Macintosh; Intel Mac OS X 14_6) AppleWebKit/605.1.15 Version/18.0 Safari/605.1.15", 0, System::Mac),
            // An iPad asking for the desktop site.
            ("", "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 Version/18.0 Safari/605.1.15", 5, System::Mobile),
            ("", "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 Mobile/15E148", 5, System::Mobile),
            ("Android", "Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 Chrome/130.0 Mobile", 5, System::Mobile),
            ("Linux", "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 Chrome/130.0", 0, System::Linux(Distro::Unknown)),
            ("", "Mozilla/5.0 (X11; Ubuntu; Linux x86_64; rv:132.0) Gecko/20100101 Firefox/132.0", 0, System::Linux(Distro::Debian)),
            ("", "Mozilla/5.0 (X11; Fedora; Linux x86_64; rv:132.0) Gecko/20100101 Firefox/132.0", 0, System::Linux(Distro::Fedora)),
            ("Chrome OS", "Mozilla/5.0 (X11; CrOS x86_64 14541.0.0) AppleWebKit/537.36 Chrome/130.0", 0, System::Other),
            ("", "", 0, System::Other),
        ];
        for (platform, agent, touch, expected) in cases {
            assert_eq!(detect(platform, agent, touch), expected, "{agent}");
        }
    }

    #[test]
    fn each_system_is_offered_its_own_package() {
        assert_eq!(System::Linux(Distro::Unknown).pick(), Some(Package::AppImage));
        assert_eq!(System::Linux(Distro::Debian).pick(), Some(Package::Deb));
        assert!(Package::Windows.suits(System::Windows));
        assert!(!Package::Mac.suits(System::Other));
        assert!(!Package::Mac.suits(System::Mobile));
        // Every package has a card to point at, and the downloadable ones a button.
        for package in Package::ALL {
            assert_eq!(package.file().is_some(), !package.button().is_empty(), "{package:?}");
        }
    }
}
