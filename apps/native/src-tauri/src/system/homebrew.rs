//! Homebrew detection and guided installation for onboarding.
//!
//! Many macOS customizations and nix-darwin `homebrew.*` modules rely on
//! Homebrew. This module probes whether `brew` is available and installs
//! Homebrew's official Apple-signed `.pkg` installer on macOS, after verifying
//! Command Line Tools and the package's Developer ID signature.

use crate::shared_types::{HomebrewInstallDataEvent, HomebrewInstallEndEvent};
use crate::state::homebrew_state;
use anyhow::{Context, Result, bail};
use log::{error, info};
use serde::Deserialize;
use std::fs::File;
use std::io;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

const HOMEBREW_LATEST_RELEASE_API: &str =
    "https://api.github.com/repos/Homebrew/brew/releases/latest";
/// Homebrew's official Apple Developer ID Team ID.
const HOMEBREW_APPLE_TEAM_ID: &str = "927JGANW46";
const HOMEBREW_ALLOWED_DOWNLOAD_PREFIX: &str = "https://github.com/Homebrew/brew/releases/download/";
const CLT_WAIT_TIMEOUT: Duration = Duration::from_secs(45 * 60);
const CLT_POLL_INTERVAL: Duration = Duration::from_secs(5);
const CLT_HEARTBEAT_EVERY: u32 = 6;

fn e2e_mock_system_enabled() -> bool {
    cfg!(debug_assertions) && crate::e2e_runtime::enabled("NIXMAC_E2E_MOCK_SYSTEM")
}

/// Checks whether Homebrew is installed by running `brew --version`.
///
/// Uses the Nix-augmented PATH so Homebrew under `/opt/homebrew/bin` or
/// `/usr/local/bin` is found when launched from Finder.
pub fn is_installed() -> bool {
    if e2e_mock_system_enabled() {
        return crate::e2e_runtime::enabled("NIXMAC_E2E_HOMEBREW_INSTALLED");
    }
    Command::new("brew")
        .arg("--version")
        .env("PATH", crate::system::nix::get_nix_path())
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

/// Returns the first line of `brew --version` when Homebrew is installed.
pub fn get_version() -> Option<String> {
    if e2e_mock_system_enabled() {
        return crate::e2e_runtime::enabled("NIXMAC_E2E_HOMEBREW_INSTALLED")
            .then(|| "Homebrew 4.0.0-mock".to_string());
    }
    let output = Command::new("brew")
        .arg("--version")
        .env("PATH", crate::system::nix::get_nix_path())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .next()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(ToOwned::to_owned)
}

/// Whether macOS Command Line Tools (or full Xcode) are configured.
pub fn command_line_tools_installed() -> bool {
    Command::new("xcode-select")
        .arg("-p")
        .env("PATH", crate::system::nix::get_nix_path())
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

/// Single-flight guard so concurrent clicks cannot spawn overlapping installers.
static INSTALL_RUNNING: AtomicBool = AtomicBool::new(false);

struct InstallGuard;

impl Drop for InstallGuard {
    fn drop(&mut self) {
        INSTALL_RUNNING.store(false, Ordering::Release);
    }
}

#[derive(Debug, Deserialize)]
struct GithubRelease {
    tag_name: String,
    assets: Vec<GithubReleaseAsset>,
}

#[derive(Debug, Deserialize)]
struct GithubReleaseAsset {
    name: String,
    browser_download_url: String,
}

fn select_pkg_download_url(release: &GithubRelease) -> Result<(String, String)> {
    let asset = release
        .assets
        .iter()
        .find(|asset| asset.name.ends_with(".pkg"))
        .ok_or_else(|| {
            anyhow::anyhow!(
                "Homebrew release {} did not include a .pkg installer asset.",
                release.tag_name
            )
        })?;

    if !asset
        .browser_download_url
        .starts_with(HOMEBREW_ALLOWED_DOWNLOAD_PREFIX)
    {
        bail!(
            "Refusing to download Homebrew installer from unexpected URL: {}",
            asset.browser_download_url
        );
    }

    Ok((asset.name.clone(), asset.browser_download_url.clone()))
}

fn verify_signature_output(stdout: &str) -> Result<()> {
    let has_apple_dev_id = stdout.lines().any(|line| {
        line.trim() == "Status: signed by a developer certificate issued by Apple for distribution"
    });
    let is_notarized = stdout
        .lines()
        .any(|line| line.trim() == "Notarization: trusted by the Apple notary service");
    let expected_team_suffix = format!("({HOMEBREW_APPLE_TEAM_ID})");
    let has_homebrew_leaf = stdout.lines().any(|line| {
        let trimmed = line.trim();
        trimmed.starts_with("1. Developer ID Installer:")
            && trimmed.ends_with(&expected_team_suffix)
    });

    if has_apple_dev_id && is_notarized && has_homebrew_leaf {
        return Ok(());
    }
    bail!(
        "Downloaded Homebrew package failed signature verification: {}",
        stdout.trim()
    );
}

fn shell_single_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn escape_applescript_string(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

fn emit_line(app: &AppHandle, line: &str) {
    let _ = app.emit(
        "homebrew:install:data",
        HomebrewInstallDataEvent {
            chunk: format!("{line}\n"),
        },
    );
}

/// Starts the guided Homebrew installation on a background thread.
///
/// Emits `homebrew:install:data` log lines and `homebrew:install:end` on
/// completion, while mirroring lifecycle state into `HomebrewInstallState`.
pub fn install_stream(app: &AppHandle) -> Result<()> {
    if INSTALL_RUNNING
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        bail!("A Homebrew install is already running.");
    }

    info!("[homebrew] install_stream: starting guided install");
    let app_handle = app.clone();
    homebrew_state::record_install_start(&app_handle);

    if e2e_mock_system_enabled() {
        std::thread::spawn(move || {
            let _guard = InstallGuard;
            emit_line(&app_handle, "==> Mocked Homebrew install started.");
            emit_line(&app_handle, "==> Mocked Homebrew install complete.");
            homebrew_state::record_install_end(&app_handle, true, None);
            let _ = app_handle.emit(
                "homebrew:install:end",
                HomebrewInstallEndEvent {
                    ok: true,
                    code: 0,
                    error: None,
                },
            );
        });
        return Ok(());
    }

    std::thread::spawn(move || {
        let _guard = InstallGuard;
        let result = run_install(&app_handle);

        // Always re-probe the real `brew` binary rather than trusting only the
        // installer exit code.
        let installed = is_installed();
        let (ok, code, error) = match result {
            Ok(()) if installed => {
                info!("[homebrew] install completed successfully");
                (true, 0, None)
            }
            Ok(()) => {
                error!("[homebrew] installer exited 0 but brew is still not detectable");
                (
                    false,
                    -1,
                    Some(
                        "The installer finished, but Homebrew could not be found afterwards. Check the log above and try again."
                            .to_string(),
                    ),
                )
            }
            Err((code, message)) => {
                error!("[homebrew] install failed (code {}): {}", code, message);
                (false, code, Some(message))
            }
        };

        homebrew_state::record_install_end(&app_handle, installed, error.clone());
        let _ = app_handle.emit(
            "homebrew:install:end",
            HomebrewInstallEndEvent { ok, code, error },
        );
    });

    Ok(())
}

fn run_install(app: &AppHandle) -> std::result::Result<(), (i32, String)> {
    ensure_command_line_tools(app)?;

    homebrew_state::record_phase(app, homebrew_state::PHASE_DOWNLOADING);
    emit_line(app, "==> Fetching latest official Homebrew installer…");

    let client = reqwest::blocking::Client::builder()
        .user_agent(concat!("nixmac/", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(300))
        .build()
        .map_err(|e| (-1, format!("Failed to initialize HTTP client: {e}")))?;

    let release: GithubRelease = client
        .get(HOMEBREW_LATEST_RELEASE_API)
        .send()
        .and_then(|resp| resp.error_for_status())
        .and_then(|resp| resp.json())
        .map_err(|e| (-1, format!("Failed to look up latest Homebrew release: {e}")))?;

    let (asset_name, download_url) =
        select_pkg_download_url(&release).map_err(|e| (-1, e.to_string()))?;

    emit_line(app, &format!("==> Downloading {asset_name}…"));

    let temp_dir = tempfile::tempdir()
        .map_err(|e| (-1, format!("Failed to create temporary directory: {e}")))?;
    let pkg_path = temp_dir.path().join(&asset_name);

    let mut response = client
        .get(&download_url)
        .send()
        .and_then(|resp| resp.error_for_status())
        .map_err(|e| (-1, format!("Failed to download {asset_name}: {e}")))?;

    let mut file = File::create(&pkg_path)
        .map_err(|e| (-1, format!("Failed to create temporary package file: {e}")))?;
    io::copy(&mut response, &mut file)
        .map_err(|e| (-1, format!("Failed while downloading {asset_name}: {e}")))?;
    drop(file);

    emit_line(app, "==> Verifying Apple Developer ID signature…");
    verify_pkg_signature(&pkg_path).map_err(|e| (-1, e.to_string()))?;

    homebrew_state::record_phase(app, homebrew_state::PHASE_INSTALLING);
    emit_line(
        app,
        "==> Running official Homebrew installer (confirm the macOS administrator prompt)…",
    );
    run_pkg_installer(app, &pkg_path)?;

    emit_line(app, "==> Homebrew installed successfully.");
    Ok(())
}

fn verify_pkg_signature(pkg_path: &Path) -> Result<()> {
    let output = Command::new("/usr/sbin/pkgutil")
        .arg("--check-signature")
        .arg(pkg_path)
        .output()
        .context("Failed to execute /usr/sbin/pkgutil to verify Homebrew package signature")?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    if !output.status.success() {
        bail!(
            "pkgutil signature check failed: {}",
            if stderr.trim().is_empty() {
                stdout.trim()
            } else {
                stderr.trim()
            }
        );
    }

    verify_signature_output(&stdout)
}
fn build_root_install_script(pkg_path: &Path) -> String {
    let quoted_src = shell_single_quote(&pkg_path.to_string_lossy());
    // Stage into a root-owned 0700 directory and verify the signature inside
    // the same elevated shell before running installer, eliminating TOCTOU on
    // the user-writable download path.
    format!(
        concat!(
            "set -euo pipefail; ",
            "STAGE=$(/usr/bin/mktemp -d /private/tmp/nixmac-homebrew.XXXXXX); ",
            "trap '/bin/rm -rf \"$STAGE\"' EXIT; ",
            "/bin/chmod 0700 \"$STAGE\"; ",
            "PKG=\"$STAGE/Homebrew.pkg\"; ",
            "/bin/cp -p {src} \"$PKG\"; ",
            "/usr/sbin/chown root:wheel \"$PKG\"; ",
            "/bin/chmod 0600 \"$PKG\"; ",
            "SIG=$(/usr/sbin/pkgutil --check-signature \"$PKG\"); ",
            "printf '%s\\n' \"$SIG\" | /usr/bin/grep -Fq 'Status: signed by a developer certificate issued by Apple for distribution'; ",
            "printf '%s\\n' \"$SIG\" | /usr/bin/grep -Fq 'Notarization: trusted by the Apple notary service'; ",
            "printf '%s\\n' \"$SIG\" | /usr/bin/grep -Eq '^[[:space:]]*1\\. Developer ID Installer:.*\\({team}\\)[[:space:]]*$'; ",
            "/usr/sbin/installer -pkg \"$PKG\" -target /"
        ),
        src = quoted_src,
        team = HOMEBREW_APPLE_TEAM_ID
    )
}

fn run_pkg_installer(app: &AppHandle, pkg_path: &Path) -> std::result::Result<(), (i32, String)> {
    let shell_cmd = build_root_install_script(pkg_path);
    let applescript = format!(
        "do shell script \"{}\" with administrator privileges",
        escape_applescript_string(&shell_cmd)
    );

    let output = Command::new("/usr/bin/osascript")
        .args(["-e", &applescript])
        .output()
        .map_err(|e| (-1, format!("Failed to launch macOS installer: {e}")))?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    for line in stdout.lines().chain(stderr.lines()) {
        if !line.trim().is_empty() {
            emit_line(app, line);
        }
    }

    if output.status.success() {
        return Ok(());
    }

    let code = output.status.code().unwrap_or(-1);
    if stderr.contains("User canceled") || stderr.contains("-128") {
        return Err((
            code,
            "Administrator authorization was cancelled. Click Try again when ready.".to_string(),
        ));
    }

    let detail = stderr.trim();
    Err((
        code,
        if detail.is_empty() {
            format!("Homebrew installer exited with status {code}.")
        } else {
            detail.to_string()
        },
    ))
}

fn ensure_command_line_tools(app: &AppHandle) -> std::result::Result<(), (i32, String)> {
    if command_line_tools_installed() {
        return Ok(());
    }

    info!("[homebrew] Command Line Tools missing; requesting install");
    homebrew_state::record_phase(app, homebrew_state::PHASE_COMMAND_LINE_TOOLS);
    emit_line(
        app,
        "==> Command Line Tools are required by Homebrew and were not found.",
    );

    match Command::new("xcode-select").arg("--install").output() {
        Ok(output) => {
            let detail = String::from_utf8_lossy(&output.stderr);
            let detail = detail.trim();
            if !detail.is_empty() {
                emit_line(app, &format!("==> xcode-select: {detail}"));
            }
        }
        Err(e) => {
            return Err((-1, format!("Failed to request Command Line Tools: {e}")));
        }
    }

    emit_line(
        app,
        "==> Complete the macOS \"Install Command Line Developer Tools\" prompt to continue.",
    );

    let start = Instant::now();
    let mut ticks: u32 = 0;
    while start.elapsed() < CLT_WAIT_TIMEOUT {
        std::thread::sleep(CLT_POLL_INTERVAL);
        if command_line_tools_installed() {
            emit_line(app, "==> Command Line Tools installed.");
            return Ok(());
        }
        ticks += 1;
        if ticks.is_multiple_of(CLT_HEARTBEAT_EVERY) {
            emit_line(
                app,
                &format!(
                    "==> Waiting for Command Line Tools… ({}m elapsed)",
                    start.elapsed().as_secs() / 60
                ),
            );
        }
    }

    Err((
        -1,
        "Timed out waiting for Command Line Tools. Install them with `xcode-select --install`, then try again."
            .to_string(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_official_homebrew_pkg_asset() {
        let release = GithubRelease {
            tag_name: "4.5.0".to_string(),
            assets: vec![
                GithubReleaseAsset {
                    name: "Homebrew-4.5.0.tar.gz".to_string(),
                    browser_download_url:
                        "https://github.com/Homebrew/brew/releases/download/4.5.0/Homebrew-4.5.0.tar.gz"
                            .to_string(),
                },
                GithubReleaseAsset {
                    name: "Homebrew-4.5.0.pkg".to_string(),
                    browser_download_url:
                        "https://github.com/Homebrew/brew/releases/download/4.5.0/Homebrew-4.5.0.pkg"
                            .to_string(),
                },
            ],
        };

        let (name, url) = select_pkg_download_url(&release).expect("pkg asset selected");
        assert_eq!(name, "Homebrew-4.5.0.pkg");
        assert!(url.ends_with("Homebrew-4.5.0.pkg"));
    }

    #[test]
    fn rejects_pkg_from_untrusted_host() {
        let release = GithubRelease {
            tag_name: "4.5.0".to_string(),
            assets: vec![GithubReleaseAsset {
                name: "Homebrew-4.5.0.pkg".to_string(),
                browser_download_url: "https://evil.example/Homebrew-4.5.0.pkg".to_string(),
            }],
        };

        let err = select_pkg_download_url(&release).expect_err("untrusted host must fail");
        assert!(err.to_string().contains("unexpected URL"));
    }

    #[test]
    fn verifies_apple_developer_id_homebrew_signature() {
        let valid = "\
Package \"Homebrew-4.5.0.pkg\":
   Status: signed by a developer certificate issued by Apple for distribution
   Notarization: trusted by the Apple notary service
   Certificate Chain:
    1. Developer ID Installer: Homebrew (927JGANW46)
";
        assert!(verify_signature_output(valid).is_ok());

        // Wrong team ID must fail even when package filename contains "Homebrew".
        let wrong_team = "\
Package \"Homebrew-4.5.0.pkg\":
   Status: signed by a developer certificate issued by Apple for distribution
   Notarization: trusted by the Apple notary service
   Certificate Chain:
    1. Developer ID Installer: Attacker Corp (DEAD123456)
";
        assert!(verify_signature_output(wrong_team).is_err());

        // Missing notarization must fail.
        let unnotarized = "\
Package \"Homebrew-4.5.0.pkg\":
   Status: signed by a developer certificate issued by Apple for distribution
   Certificate Chain:
    1. Developer ID Installer: Homebrew (927JGANW46)
";
        assert!(verify_signature_output(unnotarized).is_err());

        let invalid = "Package \"fake.pkg\":\n   Status: package is invalid\n";
        assert!(verify_signature_output(invalid).is_err());
    }

    #[test]
    fn root_install_script_stages_and_verifies_before_installer() {
        let script = build_root_install_script(Path::new("/tmp/Homebrew-4.5.0.pkg"));
        let chmod_pos = script.find("/bin/chmod 0700").expect("0700 stage dir");
        let check_pos = script
            .find("pkgutil --check-signature")
            .expect("in-root sig check");
        let team_pos = script.find("927JGANW46").expect("team id check");
        let install_pos = script
            .find("/usr/sbin/installer -pkg \"$PKG\"")
            .expect("installs staged pkg");
        assert!(chmod_pos < check_pos);
        assert!(check_pos < team_pos);
        assert!(team_pos < install_pos);
    }

    #[test]
    fn quotes_paths_safely_for_shell_and_applescript() {
        assert_eq!(shell_single_quote("/tmp/a'b/brew.pkg"), "'/tmp/a'\\''b/brew.pkg'");
        assert_eq!(
            escape_applescript_string(r#"echo "hi" \ ok"#),
            r#"echo \"hi\" \\ ok"#
        );
    }
}
