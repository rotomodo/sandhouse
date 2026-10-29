//! Getting the desktop app (`/download`), linked from the footer: Windows
//! and Linux now, macOS once the Apple developer account is set up.
//!
//! The files live in the public `Retomodo/sandhouse-releases` repo's GitHub
//! releases, put there by `.github/workflows/release-apps.yml`. The links
//! use `releases/latest/download/<name>`, which always fetches the newest
//! release, so every release must use the same file names: the ones below,
//! which the workflow's `dist/` step also uses (a test checks they agree).
//! The Nix flake (`Retomodo/sandhouse-nix-flake`) pins its own release.

use dioxus::prelude::*;

use crate::{
    Route, address,
    components::{Footer, PageMeta, TopBar},
};

const RELEASES: &str = "https://github.com/Retomodo/sandhouse-releases/releases";
const FLAKE_REPO: &str = "https://github.com/Retomodo/sandhouse-nix-flake";

const WINDOWS_SETUP: &str = "SandHouse-windows-x64-setup.exe";
const WINDOWS_MSI: &str = "SandHouse-windows-x64.msi";
const LINUX_DEB: &str = "sandhouse-linux-amd64.deb";
const LINUX_RPM: &str = "sandhouse-linux-x86_64.rpm";
const LINUX_APPIMAGE: &str = "SandHouse-linux-x86_64.AppImage";

/// The newest release's copy of `file`.
fn latest(file: &str) -> String {
    format!("{RELEASES}/latest/download/{file}")
}

#[component]
pub fn Download() -> Element {
    rsx! {
        PageMeta {
            title: "Get the app · SandHouse",
            description: "Download SandHouse for Windows and Linux: .exe and .msi installers, .deb, .rpm, AppImage and a Nix flake. macOS is coming soon.",
            path: address(&Route::Download {}),
        }
        TopBar {}
        main { class: "download-page",
            h1 { "Get the SandHouse app" }
            p { class: "download-intro",
                "The same SandHouse as the website, in a window of its own that keeps you signed in. "
                "It's free, and everything you do in it is on the website too."
            }

            section { class: "download-card", id: "windows", "aria-labelledby": "download-windows",
                div { class: "download-card-head",
                    h2 { id: "download-windows", "Windows" }
                    span { class: "download-needs", "Windows 10 or 11, 64-bit" }
                }
                p { "Download the installer, open it, and SandHouse is in your Start menu." }
                div { class: "download-actions",
                    a { class: "button button-primary", href: latest(WINDOWS_SETUP), "Download for Windows" }
                    a { class: "button button-ghost", href: latest(WINDOWS_MSI), ".msi for managed installs" }
                }
                p { class: "download-note",
                    "If Windows says it protected your PC, choose "
                    strong { "More info" }
                    ", then "
                    strong { "Run anyway" }
                    ". That warning goes away once our code signing certificate is in place."
                }
            }

            section { class: "download-card", id: "linux", "aria-labelledby": "download-linux",
                div { class: "download-card-head",
                    h2 { id: "download-linux", "Linux" }
                    span { class: "download-needs", "64-bit (x86_64)" }
                }
                p { "Pick the package for your distribution." }

                div { class: "download-option",
                    h3 { "Debian, Ubuntu, Mint, Pop!_OS" }
                    div { class: "download-actions",
                        a { class: "button button-primary", href: latest(LINUX_DEB), "Download .deb" }
                    }
                    p { class: "download-then", "Then, in the folder you saved it to:" }
                    pre { class: "download-command", code { "sudo apt install ./{LINUX_DEB}" } }
                }

                div { class: "download-option",
                    h3 { "Fedora, openSUSE, RHEL" }
                    div { class: "download-actions",
                        a { class: "button button-primary", href: latest(LINUX_RPM), "Download .rpm" }
                    }
                    p { class: "download-then", "Then, in the folder you saved it to:" }
                    pre { class: "download-command",
                        code { "sudo dnf install ./{LINUX_RPM}" }
                    }
                    p { class: "download-then",
                        "On openSUSE, use "
                        code { "sudo zypper install" }
                        " instead."
                    }
                }

                div { class: "download-option",
                    h3 { "NixOS and Nix" }
                    p { class: "download-then", "Try it without installing:" }
                    pre { class: "download-command", code { "nix run github:Retomodo/sandhouse-nix-flake" } }
                    p { class: "download-then",
                        "To keep it, add the flake to your configuration or Home Manager; "
                        a { href: FLAKE_REPO, "its README" }
                        " shows how."
                    }
                }

                div { class: "download-option",
                    h3 { "Arch and everything else" }
                    div { class: "download-actions",
                        a { class: "button button-primary", href: latest(LINUX_APPIMAGE), "Download AppImage" }
                    }
                    p { class: "download-then", "One file, nothing to install. Make it runnable, then open it:" }
                    pre { class: "download-command",
                        code { "chmod +x {LINUX_APPIMAGE}\n./{LINUX_APPIMAGE}" }
                    }
                    p { class: "download-then",
                        "If it doesn't open, install WebKitGTK 4.1 first. On Arch: "
                        code { "sudo pacman -S webkit2gtk-4.1" }
                    }
                }

                p { class: "download-note",
                    "Signing in is remembered through your desktop's keyring (GNOME Keyring or KWallet). "
                    "Without one, the app asks you to sign in each time it starts."
                }
            }

            section { class: "download-card", id: "macos", "aria-labelledby": "download-macos",
                div { class: "download-card-head",
                    h2 { id: "download-macos",
                        "macOS"
                        span { class: "soon", "Soon" }
                    }
                    span { class: "download-needs", "macOS 13 or later" }
                }
                p {
                    "We're setting up our Apple developer account, so the Mac app can be signed and "
                    "checked by Apple before you install it. Until then, SandHouse works in Safari or any other browser."
                }
                div { class: "download-actions",
                    Link { class: "button button-ghost", to: Route::discover(), "Open SandHouse in your browser" }
                }
            }

            p { class: "download-foot",
                "Earlier versions and checksums for every file are on "
                a { href: RELEASES, "the releases page" }
                "."
            }
        }
        Footer {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The workflow that makes a release names its files as this page
    /// links to them; a rename on one side only would break the buttons.
    #[test]
    fn the_release_workflow_uses_these_file_names() {
        let workflow = include_str!("../../../../.github/workflows/release-apps.yml");
        for name in [WINDOWS_SETUP, WINDOWS_MSI, LINUX_DEB, LINUX_RPM, LINUX_APPIMAGE] {
            assert!(workflow.contains(name), "release-apps.yml doesn't make {name}");
        }
    }
}
