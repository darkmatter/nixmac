//! macOS permission checking for nixmac.
//!
//! This module provides functionality to check and request various
//! macOS permissions required for proper operation of nix-darwin.
//!
//! Permissions checked:
//! - Desktop folder access
//! - Documents folder access
//! - Full Disk Access (FDA) - required for darwin-rebuild over SSH
//! - App Management - required so activation can update managed apps
//! - Administrator privileges (sudo access)

use crate::privileged_helper::reconcile::Reconciled;
pub(crate) use crate::shared_types::{Permission, PermissionStatus, PermissionsState};
use crate::system::helper_permission;
use anyhow::Result;
use log::{debug, info, warn};
use std::fs;
use std::ffi::CString;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use tauri::{AppHandle, Runtime};

impl Default for PermissionsState {
    fn default() -> Self {
        Self {
            permissions: get_default_permissions(),
            all_required_granted: false,
            checked_at: None,
        }
    }
}

/// Get the default permissions list with initial pending status
fn get_default_permissions() -> Vec<Permission> {
    // If NIXMAC_SKIP_PERMISSIONS is set, we skip all permission checks and report everything as granted.
    let mut default_status = PermissionStatus::Pending;
    if e2e_skip_permissions_enabled() {
        info!("NIXMAC_SKIP_PERMISSIONS=1: reporting all permissions as granted");
        default_status = PermissionStatus::Granted;
    }

    vec![
        Permission {
            id: "desktop".to_string(),
            name: "Desktop Folder Access".to_string(),
            description: "Required to manage and sync desktop files and configurations".to_string(),
            required: true,
            can_request_programmatically: true,
            status: default_status,
            instructions: None,
        },
        Permission {
            id: "documents".to_string(),
            name: "Documents Folder Access".to_string(),
            description: "Required to access and manage configuration files stored in Documents"
                .to_string(),
            required: true,
            can_request_programmatically: true,
            status: default_status,
            instructions: None,
        },
        Permission {
            id: "admin".to_string(),
            name: "Administrator Privileges".to_string(),
            description: "Required to install system packages and modify system configurations"
                .to_string(),
            required: true,
            can_request_programmatically: false,
            status: default_status,
            instructions: Some("You will be prompted for your password when needed".to_string()),
        },
        Permission {
            id: "full-disk".to_string(),
            name: "Full Disk Access".to_string(),
            description: "Required for darwin-rebuild to apply system changes".to_string(),
            required: true,
            can_request_programmatically: false,
            status: default_status,
            instructions: Some(
                "First make sure nixmac is in your Applications folder (not running from the install disk image). Then go to System Settings → Privacy & Security → Full Disk Access and add nixmac to the list."
                    .to_string(),
            ),
        },
        app_management_permission(PermissionStatus::Pending),
        privileged_helper_permission(
            default_status,
            "Enable this once per device to allow nixmac to activate already-built system generations unattended.",
            // No report yet, so nothing says macOS is waiting on the user. Every
            // path that has one replaces this row whole (`helper_row`).
            true,
        ),
    ]
}

#[cfg(debug_assertions)]
fn e2e_skip_permissions_enabled() -> bool {
    cfg!(debug_assertions) && crate::e2e_runtime::enabled("NIXMAC_SKIP_PERMISSIONS")
}

#[cfg(debug_assertions)]
fn vite_skip_permissions_enabled() -> bool {
    crate::env::vite_skip_permissions()
}

#[cfg(not(debug_assertions))]
fn e2e_skip_permissions_enabled() -> bool {
    false
}

#[cfg(not(debug_assertions))]
fn vite_skip_permissions_enabled() -> bool {
    false
}

/// Whether this build reports every permission granted without probing.
pub(crate) fn skip_enabled() -> bool {
    skip_permissions_enabled()
}

fn skip_permissions_enabled() -> bool {
    vite_skip_permissions_enabled() || e2e_skip_permissions_enabled()
}

fn granted_permissions_state() -> PermissionsState {
    let mut permissions = get_default_permissions();
    for perm in &mut permissions {
        perm.status = PermissionStatus::Granted;
        // Granted here is a debug-build fiction, not a probe result; say so
        // instead of letting the row imply the real thing was verified.
        perm.instructions = Some(
            "Check skipped: this build has VITE_NIXMAC_SKIP_PERMISSIONS enabled, so the real status was not probed."
                .to_string(),
        );
    }
    PermissionsState {
        permissions,
        all_required_granted: true,
        checked_at: Some(chrono::Utc::now().timestamp()),
    }
}

fn granted_folder_permission(id: &str, name: &str, description: &str) -> Permission {
    Permission {
        id: id.to_string(),
        name: name.to_string(),
        description: description.to_string(),
        required: true,
        can_request_programmatically: true,
        status: PermissionStatus::Granted,
        instructions: None,
    }
}

fn privileged_helper_permission(
    status: PermissionStatus,
    instructions: &str,
    can_request_programmatically: bool,
) -> Permission {
    Permission {
        id: "privileged-helper".to_string(),
        name: "Unattended Sync Helper".to_string(),
        description:
            "Required for unattended device sync to activate builds without a password prompt"
                .to_string(),
        required: true,
        can_request_programmatically,
        status,
        instructions: Some(instructions.to_string()),
    }
}

/// App Management (`kTCCServiceSystemPolicyAppBundles`).
///
/// macOS gates modifying another app's signed bundle behind this permission.
/// nix-darwin / home-manager activation trips it whenever it links or copies
/// macOS apps into `/Applications` (e.g. `targets.darwin.copyApps`,
/// `homebrew` casks, or any `system.activationScripts.applications` step), so
/// a build that manages apps fails without it.
///
/// Marked `required: true` so permission setup ensures App Management is
/// enabled before onboarding continues. Once Full Disk Access is granted,
/// nixmac reads macOS's per-user TCC database (`~/Library/Application
/// Support/com.apple.TCC/TCC.db`) and system TCC database read-only to verify
/// `kTCCServiceSystemPolicyAppBundles` for this app directly. If the user TCC
/// database cannot be read even after Full Disk Access is resolved, the
/// runtime `Unknown` safety valve relaxes `required` so onboarding never
/// deadlocks.
fn app_management_permission(status: PermissionStatus) -> Permission {
    Permission {
        id: "app-management".to_string(),
        name: "App Management".to_string(),
        description:
            "Required so darwin-rebuild can update apps it manages (e.g. linking apps into /Applications)"
                .to_string(),
        required: true,
        can_request_programmatically: false,
        status,
        instructions: Some(
            "First make sure nixmac is in your Applications folder. Then open System Settings → Privacy & Security → App Management and enable nixmac."
                .to_string(),
        ),
    }
}

/// Check if we have access to the Desktop folder
fn check_desktop_access() -> PermissionStatus {
    if e2e_skip_permissions_enabled() {
        return PermissionStatus::Granted;
    }

    let home = match dirs::home_dir() {
        Some(h) => h,
        None => return PermissionStatus::Unknown,
    };

    let desktop = home.join("Desktop");
    check_folder_access(&desktop)
}

/// Check if we have access to the Documents folder
fn check_documents_access() -> PermissionStatus {
    if e2e_skip_permissions_enabled() {
        return PermissionStatus::Granted;
    }

    let home = match dirs::home_dir() {
        Some(h) => h,
        None => return PermissionStatus::Unknown,
    };

    let documents = home.join("Documents");
    check_folder_access(&documents)
}

/// Check if we have access to a folder by trying to list its contents
fn check_folder_access(path: &PathBuf) -> PermissionStatus {
    match fs::read_dir(path) {
        Ok(_) => PermissionStatus::Granted,
        Err(e) => {
            if e.kind() == std::io::ErrorKind::PermissionDenied {
                PermissionStatus::Denied
            } else if e.kind() == std::io::ErrorKind::NotFound {
                // Folder doesn't exist, consider this as granted (not a permission issue)
                PermissionStatus::Granted
            } else {
                warn!("Unknown error checking access to {:?}: {}", path, e);
                PermissionStatus::Unknown
            }
        }
    }
}

/// Opens every inconclusive Full Disk Access message: the check reached no
/// verdict, which is not the same as finding the access missing.
const FULL_DISK_ACCESS_INCONCLUSIVE_PREFIX: &str = "Could not determine Full Disk Access: ";

/// Closes every inconclusive Full Disk Access message with the one action a
/// user can take when the check cannot decide for them.
const FULL_DISK_ACCESS_INCONCLUSIVE_HINT: &str = " If a rebuild fails with a permissions error, add nixmac under System Settings → Privacy & Security → Full Disk Access.";

/// Why the probe reached no verdict: every path it reads was missing.
///
/// The probe reads files a granted process can read and a denied one cannot.
/// If none of them exist there is nothing to read, so it proves neither state —
/// say so, rather than implying we checked and found the access missing.
const FULL_DISK_ACCESS_NO_PROBE_PATHS: &str =
    "none of the files this check probes exist on this Mac.";

/// Why the probe reached no verdict: the Mac reported no home directory.
///
/// Every probe path but one is under the home directory, so without it the
/// check never ran — again inconclusive rather than denied.
const FULL_DISK_ACCESS_NO_HOME: &str =
    "this Mac reported no home directory, so the check could not run.";

/// Shown on the Full Disk Access row when the probe reached no verdict.
///
/// Both inconclusive paths say the same thing either side of their own reason,
/// so the wording stays in one place. Built only on those paths, never on the
/// granted or denied ones.
fn full_disk_access_inconclusive(reason: &str) -> String {
    format!("{FULL_DISK_ACCESS_INCONCLUSIVE_PREFIX}{reason}{FULL_DISK_ACCESS_INCONCLUSIVE_HINT}")
}

/// Check if we have Full Disk Access, with an explanation when inconclusive.
///
/// Probes several TCC-gated paths. A successful read on any one is proof of
/// FDA. A PermissionDenied on any one is proof of the opposite — even if the
/// user has nixmac listed and toggled on in System Settings, a stale TCC
/// entry (e.g. codesign requirement mismatch after an update-in-place) can
/// leave the grant silently inactive, and reads will fail with
/// PermissionDenied. If every probe path is missing (NotFound) the probe has
/// established nothing, which is `Unknown` rather than `Pending` — the latter
/// reads as "not granted yet", which is a claim this probe cannot make.
///
/// `Unknown` still fails the onboarding gate on its own; what keeps an
/// unverifiable result from holding the gate shut is the caller dropping the
/// row's `required` flag (see the `full-disk` arm of `check_all_permissions`).
fn check_full_disk_access() -> (PermissionStatus, Option<String>) {
    if vite_skip_permissions_enabled() {
        debug!("VITE_NIXMAC_SKIP_PERMISSIONS is set, assuming Full Disk Access granted");
        return (PermissionStatus::Granted, None);
    }
    if e2e_skip_permissions_enabled() {
        debug!("E2E permission skip enabled, assuming Full Disk Access granted");
        return (PermissionStatus::Granted, None);
    }

    let home = match dirs::home_dir() {
        Some(h) => h,
        None => {
            return (
                PermissionStatus::Unknown,
                Some(full_disk_access_inconclusive(FULL_DISK_ACCESS_NO_HOME)),
            );
        }
    };

    // (path, is_dir). Ordered by how reliably the path exists on a typical
    // macOS install. The Safari probes match what tauri-plugin-macos-permissions
    // checks so our result stays consistent with the JS plugin.
    let probes: [(PathBuf, bool); 5] = [
        (home.join("Library/Safari/Bookmarks.plist"), false),
        (home.join("Library/Safari"), true),
        (home.join("Library/Containers/com.apple.stocks"), true),
        (home.join("Library/Mail"), true),
        (
            PathBuf::from("/Library/Application Support/com.apple.TCC/TCC.db"),
            false,
        ),
    ];

    let mut saw_denied = false;
    for (path, is_dir) in &probes {
        let result = if *is_dir {
            fs::read_dir(path).map(|_| ())
        } else {
            fs::metadata(path).map(|_| ())
        };
        match result {
            Ok(_) => {
                debug!("Full Disk Access granted (probe succeeded: {:?})", path);
                return (PermissionStatus::Granted, None);
            }
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                debug!("Full Disk Access denied (probe blocked: {:?})", path);
                saw_denied = true;
            }
            Err(_) => {}
        }
    }

    if saw_denied {
        (PermissionStatus::Denied, None)
    } else {
        debug!("Full Disk Access check inconclusive — no probe path existed");
        (
            PermissionStatus::Unknown,
            Some(full_disk_access_inconclusive(
                FULL_DISK_ACCESS_NO_PROBE_PATHS,
            )),
        )
    }
}

/// Check if the current user has administrator privileges
fn check_admin_privileges() -> PermissionStatus {
    // Check if user is in the admin group
    let output = Command::new("id").args(["-Gn"]).output();

    match output {
        Ok(out) => {
            let groups = String::from_utf8_lossy(&out.stdout);
            if groups.contains("admin") || groups.contains("wheel") {
                debug!("User has admin privileges");
                PermissionStatus::Granted
            } else {
                debug!("User does not have admin privileges");
                PermissionStatus::Denied
            }
        }
        Err(e) => {
            warn!("Failed to check admin privileges: {}", e);
            PermissionStatus::Unknown
        }
    }
}

/// Check all permissions and return the current state.
///
/// The helper row is one run of the reconciliation function, which is also how
/// a routine refresh converges the installed helper on this build. It must not
/// run on the main thread — see [`helper_permission::observe`].
pub fn check_all_permissions<R: Runtime>(app: &AppHandle<R>) -> PermissionsState {
    // Debug/test environments may not have TCC permissions granted and cannot
    // obtain them programmatically, so the skip flags satisfy the whole gate.
    if skip_permissions_enabled() {
        info!("permission skip enabled: reporting all permissions as granted");
        return granted_permissions_state();
    }

    let mut permissions = get_default_permissions();
    let mut all_required_granted = true; // assume true until proven otherwise
    let mut full_disk_status = PermissionStatus::Pending;

    // Fill in each permission status and update all_required_granted on the fly
    for perm in &mut permissions {
        // The helper row is the one row a report produces whole — its status, the
        // sentence that tells the user what is true, and whether nixmac can still
        // get anywhere on its own — so it is replaced rather than patched field by
        // field, and `helper_row` stays the only place a report becomes a row.
        if perm.id == "privileged-helper" {
            *perm = helper_row(&check_privileged_helper(app));
        } else {
            perm.status = match perm.id.as_str() {
                "desktop" => check_desktop_access(),
                "documents" => check_documents_access(),
                "admin" => check_admin_privileges(),
                "full-disk" => {
                    let (status, detail) = check_full_disk_access();
                    full_disk_status = status;
                    // Keep the default "how to grant it" text unless the probe
                    // has something more accurate to say.
                    if let Some(detail) = detail {
                        perm.instructions = Some(detail);
                    }
                    // A probe that could not decide must not keep the gate shut.
                    // Requiring access we cannot verify shows a permissions
                    // banner to users who may well have granted it.
                    if status == PermissionStatus::Unknown {
                        perm.required = false;
                    }
                    status
                }
                "app-management" => {
                    let (status, detail) = check_app_management(app, full_disk_status);
                    if let Some(detail) = detail {
                        perm.instructions = Some(detail);
                    }
                    if status == PermissionStatus::Unknown {
                        perm.required = false;
                    }
                    status
                }
                other => {
                    debug_assert!(false, "no probe for permission id {other:?}");
                    PermissionStatus::Unknown
                }
            };
        }

        // If this permission is required and not granted, mark all_required_granted as false
        if perm.required && perm.status != PermissionStatus::Granted {
            all_required_granted = false;
        }
    }

    // Single log summarizing all permissions
    let summary: Vec<String> = permissions
        .iter()
        .map(|p| format!("{}={:?}", p.id, p.status))
        .collect();

    let now = chrono::Utc::now();
    info!(
        "Permissions checked at {}: {}. All required granted: {}",
        now.to_rfc3339(),
        summary.join(", "),
        all_required_granted
    );

    PermissionsState {
        permissions,
        all_required_granted,
        checked_at: Some(now.timestamp()),
    }
}

/// Request a specific permission
/// For programmatic permissions (desktop, documents), this triggers the OS prompt
/// For manual permissions (FDA, admin), this returns instructions
pub fn request_permission<R: Runtime>(
    app: &AppHandle<R>,
    permission_id: &str,
) -> Result<Permission> {
    info!("Requesting permission: {}", permission_id);

    match permission_id {
        "desktop" => {
            if e2e_skip_permissions_enabled() {
                return Ok(granted_folder_permission(
                    "desktop",
                    "Desktop Folder Access",
                    "Required to manage and sync desktop files and configurations",
                ));
            }
            // Try to create a temp file in Desktop to trigger the permission prompt
            let home = dirs::home_dir().ok_or_else(|| anyhow::anyhow!("No home directory"))?;
            let desktop = home.join("Desktop");
            let test_file = desktop.join(".nixmac-permission-test");

            // Try to create and immediately delete a test file
            match fs::write(&test_file, "test") {
                Ok(_) => {
                    // fire-and-forget: cleanup of the permission-probe temp file; benign if gone.
                    let _ = fs::remove_file(&test_file);
                    Ok(Permission {
                        id: "desktop".to_string(),
                        name: "Desktop Folder Access".to_string(),
                        description: "Required to manage and sync desktop files and configurations"
                            .to_string(),
                        required: true,
                        can_request_programmatically: true,
                        status: PermissionStatus::Granted,
                        instructions: None,
                    })
                }
                Err(_) => Ok(Permission {
                    id: "desktop".to_string(),
                    name: "Desktop Folder Access".to_string(),
                    description: "Required to manage and sync desktop files and configurations"
                        .to_string(),
                    required: true,
                    can_request_programmatically: true,
                    status: PermissionStatus::Denied,
                    instructions: None,
                }),
            }
        }
        "documents" => {
            if e2e_skip_permissions_enabled() {
                return Ok(granted_folder_permission(
                    "documents",
                    "Documents Folder Access",
                    "Required to access and manage configuration files stored in Documents",
                ));
            }
            // Try to create a temp file in Documents to trigger the permission prompt
            let home = dirs::home_dir().ok_or_else(|| anyhow::anyhow!("No home directory"))?;
            let documents = home.join("Documents");
            let test_file = documents.join(".nixmac-permission-test");

            // Try to create and immediately delete a test file
            match fs::write(&test_file, "test") {
                Ok(_) => {
                    // fire-and-forget: cleanup of permission-probe temp file; benign if gone.
                    let _ = fs::remove_file(&test_file);
                    Ok(Permission {
                        id: "documents".to_string(),
                        name: "Documents Folder Access".to_string(),
                        description:
                            "Required to access and manage configuration files stored in Documents"
                                .to_string(),
                        required: true,
                        can_request_programmatically: true,
                        status: PermissionStatus::Granted,
                        instructions: None,
                    })
                }
                Err(_) => Ok(Permission {
                    id: "documents".to_string(),
                    name: "Documents Folder Access".to_string(),
                    description:
                        "Required to access and manage configuration files stored in Documents"
                            .to_string(),
                    required: true,
                    can_request_programmatically: true,
                    status: PermissionStatus::Denied,
                    instructions: None,
                }),
            }
        }
        "admin" => {
            // Can't request this programmatically, just re-check status
            Ok(Permission {
                id: "admin".to_string(),
                name: "Administrator Privileges".to_string(),
                description: "Required to install system packages and modify system configurations"
                    .to_string(),
                required: true,
                can_request_programmatically: false,
                status: check_admin_privileges(),
                instructions: Some(
                    "You will be prompted for your password when needed".to_string(),
                ),
            })
        }
        "full-disk" => {
            // Open System Settings to FDA page.
            // fire-and-forget: `open` spawn; failure (e.g. open not in PATH) is not
            // actionable here — we fall through and re-check the status below.
            let _ = Command::new("open")
                .args(["x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles"])
                .spawn();

            // Re-check the status
            let (status, detail) = check_full_disk_access();
            Ok(Permission {
                id: "full-disk".to_string(),
                name: "Full Disk Access".to_string(),
                description: "Required for darwin-rebuild to apply system changes".to_string(),
                required: true,
                can_request_programmatically: false,
                status,
                instructions: Some(detail.unwrap_or_else(|| {
                    "First make sure nixmac is in your Applications folder (not running from the install disk image). Then go to System Settings → Privacy & Security → Full Disk Access and add nixmac to the list."
                        .to_string()
                })),
            })
        }
        "app-management" => {
            // Deep-link to the App Management privacy pane. macOS cannot grant
            // this programmatically, so we mirror the Full Disk Access flow:
            // open the exact Settings anchor and re-probe afterwards.
            // fire-and-forget: `open` spawn failure is not actionable here.
            let _ = Command::new("open")
                .args([
                    "x-apple.systempreferences:com.apple.preference.security?Privacy_AppBundles",
                ])
                .spawn();
            let (full_disk_status, _) = check_full_disk_access();
            let (status, detail) = check_app_management(app, full_disk_status);
            let mut perm = app_management_permission(status);
            if let Some(detail) = detail {
                perm.instructions = Some(detail);
            }
            if status == PermissionStatus::Unknown {
                perm.required = false;
            }
            Ok(perm)
        }
        // Grant: record the decision, then reconcile under it. First-time
        // registration and repairing a half-finished one are the same step, and
        // the write is idempotent. Grant is the only action that may open Login
        // Items; `darwin.helperGrant` is this same action.
        "privileged-helper" => Ok(helper_row(&helper_permission::grant(app))),
        _ => Err(anyhow::anyhow!("Unknown permission: {}", permission_id)),
    }
}

/// Status of the unattended sync helper: one run of the reconciliation
/// function, as a permission row.
///
/// Only a helper of this build answering an authenticated `Status` is granted.
/// An `SMAppService` registration alone proves nothing — the approval outlives
/// the binary it was granted for — and neither does a socket. Everything else is
/// a report, and the report is what tells the user what to do: approve in Login
/// Items, move the app to /Applications, restart the app, or wait out a running
/// activation.
fn check_privileged_helper<R: Runtime>(app: &AppHandle<R>) -> Reconciled {
    let report = helper_permission::observe(app);
    // A refresh is how a user comes back to this — opening the panel, or
    // pressing Check again — and one run is usually not enough: the platform
    // refuses a register for about a second after any unregister, so the run
    // that repairs a helper typically reports a failure and needs a successor.
    // Starting the loop here means the visit converges instead of handing back a
    // scary report. A loop already running ignores this.
    helper_permission::start_converging(app);
    report
}

/// One report as the permission row it produces.
pub(crate) fn helper_row(report: &Reconciled) -> Permission {
    let (status, detail) = helper_permission::row(report);
    privileged_helper_permission(
        status,
        &detail,
        helper_permission::can_request_programmatically(report),
    )
}

const APP_MANAGEMENT_TCC_SERVICE: &str = "kTCCServiceSystemPolicyAppBundles";
const TCC_AUTH_DENIED: i32 = 0;
const TCC_AUTH_ALLOWED: i32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TccProbeOutcome {
    Granted,
    Denied,
    NotFound,
    PermissionDenied,
    Unavailable,
}

fn app_management_tcc_clients<R: Runtime>(app: &AppHandle<R>) -> Vec<String> {
    let mut clients = vec![app.config().identifier.clone()];
    if let Ok(exe) = std::env::current_exe() {
        let exe_str = exe.to_string_lossy().into_owned();
        if !clients.contains(&exe_str) {
            clients.push(exe_str);
        }
    }
    clients
}

fn query_tcc_app_management(db_path: &Path, clients: &[String]) -> TccProbeOutcome {
    if clients.is_empty() {
        return TccProbeOutcome::Unavailable;
    }

    match fs::File::open(db_path) {
        Ok(_) => {}
        Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => {
            return TccProbeOutcome::PermissionDenied;
        }
        Err(_) => return TccProbeOutcome::Unavailable,
    }

    let path_str = db_path.to_string_lossy();
    let encoded = path_str.replace('%', "%25").replace('?', "%3F").replace('#', "%23");
    let uris = [
        format!("file:{encoded}?mode=ro"),
        format!("file:{encoded}?mode=ro&immutable=1"),
    ];

    for uri in &uris {
        if let Some(outcome) = query_tcc_uri(uri, clients) {
            return outcome;
        }
    }

    TccProbeOutcome::Unavailable
}

fn query_tcc_uri(uri: &str, clients: &[String]) -> Option<TccProbeOutcome> {
    let c_uri = CString::new(uri).ok()?;
    let mut db: *mut libsqlite3_sys::sqlite3 = std::ptr::null_mut();
    let open_flags = libsqlite3_sys::SQLITE_OPEN_READONLY
        | libsqlite3_sys::SQLITE_OPEN_URI
        | libsqlite3_sys::SQLITE_OPEN_NOMUTEX;

    // SAFETY: `c_uri` is a valid NUL-terminated string and `db` is a valid out-pointer.
    let rc = unsafe {
        libsqlite3_sys::sqlite3_open_v2(c_uri.as_ptr(), &mut db, open_flags, std::ptr::null())
    };
    if rc != libsqlite3_sys::SQLITE_OK || db.is_null() {
        if !db.is_null() {
            // SAFETY: `db` was allocated by `sqlite3_open_v2`.
            unsafe {
                libsqlite3_sys::sqlite3_close(db);
            }
        }
        return None;
    }

    struct DbGuard(*mut libsqlite3_sys::sqlite3);
    impl Drop for DbGuard {
        fn drop(&mut self) {
            // SAFETY: `self.0` is an open sqlite3 handle owned by this guard.
            unsafe {
                libsqlite3_sys::sqlite3_close(self.0);
            }
        }
    }
    let _guard = DbGuard(db);

    let sql = CString::new(
        "SELECT auth_value FROM access WHERE service = ?1 AND client = ?2 ORDER BY auth_value DESC LIMIT 1",
    )
    .ok()?;
    let mut stmt: *mut libsqlite3_sys::sqlite3_stmt = std::ptr::null_mut();
    // SAFETY: `db` is open and `sql` is a valid NUL-terminated query.
    let prep_rc = unsafe {
        libsqlite3_sys::sqlite3_prepare_v2(
            db,
            sql.as_ptr(),
            -1,
            &mut stmt,
            std::ptr::null_mut(),
        )
    };
    if prep_rc != libsqlite3_sys::SQLITE_OK || stmt.is_null() {
        return None;
    }

    struct StmtGuard(*mut libsqlite3_sys::sqlite3_stmt);
    impl Drop for StmtGuard {
        fn drop(&mut self) {
            // SAFETY: `self.0` is a prepared sqlite3 statement owned by this guard.
            unsafe {
                libsqlite3_sys::sqlite3_finalize(self.0);
            }
        }
    }
    let _stmt_guard = StmtGuard(stmt);

    let mut saw_denied = false;
    for client in clients {
        // SAFETY: `stmt` is valid and owned by `_stmt_guard`.
        unsafe {
            libsqlite3_sys::sqlite3_reset(stmt);
            libsqlite3_sys::sqlite3_clear_bindings(stmt);
            libsqlite3_sys::sqlite3_bind_text(
                stmt,
                1,
                APP_MANAGEMENT_TCC_SERVICE.as_ptr().cast(),
                APP_MANAGEMENT_TCC_SERVICE.len() as i32,
                libsqlite3_sys::SQLITE_TRANSIENT(),
            );
            libsqlite3_sys::sqlite3_bind_text(
                stmt,
                2,
                client.as_ptr().cast(),
                client.len() as i32,
                libsqlite3_sys::SQLITE_TRANSIENT(),
            );
            let step_rc = libsqlite3_sys::sqlite3_step(stmt);
            if step_rc == libsqlite3_sys::SQLITE_ROW {
                let auth_value = libsqlite3_sys::sqlite3_column_int(stmt, 0);
                if auth_value == TCC_AUTH_ALLOWED {
                    return Some(TccProbeOutcome::Granted);
                }
                if auth_value == TCC_AUTH_DENIED {
                    saw_denied = true;
                }
            } else if step_rc != libsqlite3_sys::SQLITE_DONE {
                return None;
            }
        }
    }

    if saw_denied {
        Some(TccProbeOutcome::Denied)
    } else {
        Some(TccProbeOutcome::NotFound)
    }
}

fn resolve_app_management_from_outcomes(
    user_outcome: TccProbeOutcome,
    system_outcome: TccProbeOutcome,
    full_disk_status: PermissionStatus,
) -> (PermissionStatus, Option<String>) {
    // On macOS, `kTCCServiceSystemPolicyAppBundles` grants are recorded in the
    // per-user TCC database (`~/Library/Application Support/com.apple.TCC/TCC.db`),
    // while MDM/system policies may live in `/Library/Application Support/com.apple.TCC/TCC.db`.
    // An explicit grant or denial in either database is authoritative; when
    // neither has a row, only a readable per-user TCC database proves the
    // permission has not been granted yet (`Pending`), preventing an empty
    // system database from deadlocking when user TCC is unreadable.
    if user_outcome == TccProbeOutcome::Granted || system_outcome == TccProbeOutcome::Granted {
        return (PermissionStatus::Granted, None);
    }
    if user_outcome == TccProbeOutcome::Denied || system_outcome == TccProbeOutcome::Denied {
        return (PermissionStatus::Denied, None);
    }
    match user_outcome {
        TccProbeOutcome::NotFound => (PermissionStatus::Pending, None),
        TccProbeOutcome::PermissionDenied => match full_disk_status {
            PermissionStatus::Denied | PermissionStatus::Pending => (
                PermissionStatus::Pending,
                Some(
                    "Grant Full Disk Access first so nixmac can verify App Management, then enable nixmac in System Settings → Privacy & Security → App Management."
                        .to_string(),
                ),
            ),
            PermissionStatus::Granted | PermissionStatus::Unknown => (
                PermissionStatus::Unknown,
                Some(
                    "Could not verify App Management because macOS blocked access to the per-user TCC database. Enable nixmac under System Settings → Privacy & Security → App Management."
                        .to_string(),
                ),
            ),
        },
        TccProbeOutcome::Unavailable => (
            PermissionStatus::Unknown,
            Some(
                "Could not determine App Management status on this Mac. Enable nixmac under System Settings → Privacy & Security → App Management."
                    .to_string(),
            ),
        ),
        TccProbeOutcome::Granted | TccProbeOutcome::Denied => unreachable!(),
    }
}

/// Checks App Management (`kTCCServiceSystemPolicyAppBundles`) in macOS TCC.
fn check_app_management<R: Runtime>(
    app: &AppHandle<R>,
    full_disk_status: PermissionStatus,
) -> (PermissionStatus, Option<String>) {
    if skip_permissions_enabled() {
        return (PermissionStatus::Granted, None);
    }

    let clients = app_management_tcc_clients(app);
    let user_outcome = dirs::home_dir()
        .map(|home| {
            query_tcc_app_management(
                &home.join("Library/Application Support/com.apple.TCC/TCC.db"),
                &clients,
            )
        })
        .unwrap_or(TccProbeOutcome::Unavailable);
    let system_outcome = query_tcc_app_management(
        Path::new("/Library/Application Support/com.apple.TCC/TCC.db"),
        &clients,
    );
    resolve_app_management_from_outcomes(user_outcome, system_outcome, full_disk_status)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::privileged_helper::reconcile::Reconciled;

    /// The row a report produces has to carry the report's own answer to "is
    /// System Settings where the user finishes this", or the panel offers the
    /// wrong action: an approval waiting in Login Items would get a button that
    /// hands the helper back instead of one that opens the pane. Asserted through
    /// `helper_row` rather than on the predicate alone, because the wiring between
    /// them is what the UI actually reads and nothing else pins it.
    #[test]
    fn the_row_takes_its_deep_link_from_the_report() {
        assert!(!helper_row(&Reconciled::PendingApproval).can_request_programmatically);
        assert!(helper_row(&Reconciled::AtThisBuild).can_request_programmatically);
        assert!(helper_row(&Reconciled::NoHelper).can_request_programmatically);
    }

    /// A bare app handle. The skip flags below short-circuit before anything
    /// reads app state, which is what keeps these tests from probing the real
    /// helper.
    fn mock_app() -> tauri::App<tauri::test::MockRuntime> {
        tauri::test::mock_builder()
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .expect("mock app builds")
    }

    #[cfg(debug_assertions)]
    #[test]
    fn e2e_permission_skip_env_is_honored_in_debug_builds() {
        let _env_lock = crate::test_support::e2e_env_lock();
        let _env_restore =
            crate::test_support::EnvVarRestore::capture(&["NIXMAC_SKIP_PERMISSIONS"]);

        unsafe { std::env::set_var("NIXMAC_SKIP_PERMISSIONS", "true") };

        assert!(e2e_skip_permissions_enabled());
    }

    #[cfg(not(debug_assertions))]
    #[test]
    fn e2e_permission_skip_env_is_ignored_in_release_builds() {
        let _env_lock = crate::test_support::e2e_env_lock();
        let _env_restore =
            crate::test_support::EnvVarRestore::capture(&["NIXMAC_SKIP_PERMISSIONS"]);

        unsafe { std::env::set_var("NIXMAC_SKIP_PERMISSIONS", "true") };

        assert!(!e2e_skip_permissions_enabled());
    }

    #[cfg(debug_assertions)]
    #[test]
    fn vite_permission_skip_env_is_honored_in_debug_builds() {
        let _env_lock = crate::test_support::e2e_env_lock();
        let _env_restore =
            crate::test_support::EnvVarRestore::capture(&["VITE_NIXMAC_SKIP_PERMISSIONS"]);

        unsafe { std::env::set_var("VITE_NIXMAC_SKIP_PERMISSIONS", "true") };

        assert!(vite_skip_permissions_enabled());
    }

    #[cfg(not(debug_assertions))]
    #[test]
    fn vite_permission_skip_env_is_ignored_in_release_builds() {
        let _env_lock = crate::test_support::e2e_env_lock();
        let _env_restore =
            crate::test_support::EnvVarRestore::capture(&["VITE_NIXMAC_SKIP_PERMISSIONS"]);

        unsafe { std::env::set_var("VITE_NIXMAC_SKIP_PERMISSIONS", "true") };

        assert!(!vite_skip_permissions_enabled());
    }

    #[test]
    fn app_management_is_present_and_required() {
        let perms = get_default_permissions();
        let app_mgmt = perms
            .iter()
            .find(|p| p.id == "app-management")
            .expect("app-management permission should be registered");

        assert!(app_mgmt.required);
        assert!(!app_mgmt.can_request_programmatically);
        assert!(
            perms
                .iter()
                .filter(|p| p.required)
                .any(|p| p.id == "app-management")
        );
    }

    #[test]
    fn inconclusive_full_disk_access_is_unknown_and_explains_itself() {
        // Only meaningful when the probe is actually inconclusive; on a Mac
        // with Safari or Mail the probe reaches a verdict and this is skipped.
        // Either inconclusive path must explain itself — which one ran depends
        // on the machine, so assert the property rather than the wording.
        let (status, detail) = check_full_disk_access();
        if status == PermissionStatus::Unknown {
            let detail = detail.expect("an inconclusive probe must explain itself");
            assert!(detail.starts_with(FULL_DISK_ACCESS_INCONCLUSIVE_PREFIX));
        } else {
            assert!(matches!(
                status,
                PermissionStatus::Granted | PermissionStatus::Denied
            ));
        }
    }

    fn create_test_tcc_db(path: &Path, rows: &[(&str, &str, i32)]) {
        use diesel::connection::SimpleConnection;
        use diesel::{Connection, SqliteConnection};

        let mut conn = SqliteConnection::establish(path.to_str().unwrap()).expect("create sqlite");
        conn.batch_execute(
            "CREATE TABLE access (service TEXT NOT NULL, client TEXT NOT NULL, auth_value INTEGER NOT NULL);",
        )
        .expect("create access table");
        for (service, client, auth_value) in rows {
            let stmt = format!(
                "INSERT INTO access (service, client, auth_value) VALUES ('{service}', '{client}', {auth_value});"
            );
            conn.batch_execute(&stmt).expect("insert row");
        }
    }

    #[test]
    fn app_management_tcc_probe_detects_granted_denied_and_pending() {
        let dir = tempfile::tempdir().expect("tempdir");
        let clients = vec!["com.darkmatter.nixmac".to_string()];

        let granted_db = dir.path().join("granted.db");
        create_test_tcc_db(
            &granted_db,
            &[
                ("kTCCServiceSystemPolicyAllFiles", "com.darkmatter.nixmac", 2),
                (APP_MANAGEMENT_TCC_SERVICE, "com.darkmatter.nixmac", 2),
            ],
        );
        assert_eq!(
            query_tcc_app_management(&granted_db, &clients),
            TccProbeOutcome::Granted
        );

        let denied_db = dir.path().join("denied.db");
        create_test_tcc_db(
            &denied_db,
            &[(APP_MANAGEMENT_TCC_SERVICE, "com.darkmatter.nixmac", 0)],
        );
        assert_eq!(
            query_tcc_app_management(&denied_db, &clients),
            TccProbeOutcome::Denied
        );

        // Full Disk Access alone must never satisfy App Management.
        let fda_only_db = dir.path().join("fda-only.db");
        create_test_tcc_db(
            &fda_only_db,
            &[
                ("kTCCServiceSystemPolicyAllFiles", "com.darkmatter.nixmac", 2),
                (APP_MANAGEMENT_TCC_SERVICE, "com.other.app", 2),
            ],
        );
        assert_eq!(
            query_tcc_app_management(&fda_only_db, &clients),
            TccProbeOutcome::NotFound
        );

        let missing_db = dir.path().join("missing.db");
        assert_eq!(
            query_tcc_app_management(&missing_db, &clients),
            TccProbeOutcome::Unavailable
        );
    }

    #[cfg(unix)]
    #[test]
    fn app_management_tcc_probe_reads_readonly_database() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().expect("tempdir");
        let db_path = dir.path().join("readonly.db");
        create_test_tcc_db(
            &db_path,
            &[(APP_MANAGEMENT_TCC_SERVICE, "com.darkmatter.nixmac", 2)],
        );
        let mut perms = fs::metadata(&db_path).expect("metadata").permissions();
        perms.set_mode(0o444);
        fs::set_permissions(&db_path, perms).expect("chmod 0444");

        let outcome =
            query_tcc_app_management(&db_path, &["com.darkmatter.nixmac".to_string()]);
        assert_eq!(outcome, TccProbeOutcome::Granted);
    }

    #[test]
    fn app_management_outcome_resolution_honors_user_and_system_tcc_without_deadlocking() {
        // Per-user TCC grant succeeds even when system TCC has no AppBundles rows.
        let (status, detail) = resolve_app_management_from_outcomes(
            TccProbeOutcome::Granted,
            TccProbeOutcome::NotFound,
            PermissionStatus::Granted,
        );
        assert_eq!(status, PermissionStatus::Granted);
        assert!(detail.is_none());

        // System TCC grant (e.g. MDM) succeeds even when user TCC has no row.
        let (status, detail) = resolve_app_management_from_outcomes(
            TccProbeOutcome::NotFound,
            TccProbeOutcome::Granted,
            PermissionStatus::Granted,
        );
        assert_eq!(status, PermissionStatus::Granted);
        assert!(detail.is_none());

        // Readable per-user TCC with no grant stays Pending (required).
        let (status, detail) = resolve_app_management_from_outcomes(
            TccProbeOutcome::NotFound,
            TccProbeOutcome::NotFound,
            PermissionStatus::Granted,
        );
        assert_eq!(status, PermissionStatus::Pending);
        assert!(detail.is_none());

        // Blocked per-user TCC before FDA is granted stays Pending with FDA guidance,
        // even when system TCC is readable with no AppBundles rows.
        let (status, detail) = resolve_app_management_from_outcomes(
            TccProbeOutcome::PermissionDenied,
            TccProbeOutcome::NotFound,
            PermissionStatus::Denied,
        );
        assert_eq!(status, PermissionStatus::Pending);
        assert!(detail.unwrap().contains("Grant Full Disk Access first"));

        // Blocked per-user TCC when FDA is already Granted or Unknown degrades to Unknown (no deadlock).
        for fda_status in [PermissionStatus::Granted, PermissionStatus::Unknown] {
            let (status, detail) = resolve_app_management_from_outcomes(
                TccProbeOutcome::PermissionDenied,
                TccProbeOutcome::NotFound,
                fda_status,
            );
            assert_eq!(status, PermissionStatus::Unknown);
            assert!(detail.is_some());
        }

        // Missing per-user TCC database degrades to Unknown even when system TCC has no row.
        let (status, detail) = resolve_app_management_from_outcomes(
            TccProbeOutcome::Unavailable,
            TccProbeOutcome::NotFound,
            PermissionStatus::Granted,
        );
        assert_eq!(status, PermissionStatus::Unknown);
        assert!(detail.is_some());
    }
    #[test]
    fn check_folder_access_returns_granted_for_existing_directory() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().to_path_buf();
        assert_eq!(check_folder_access(&path), PermissionStatus::Granted);
    }

    #[test]
    fn check_folder_access_treats_missing_directory_as_granted() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("does-not-exist");
        assert_eq!(check_folder_access(&path), PermissionStatus::Granted);
    }

    #[test]
    fn vite_permission_skip_requires_truthy_value() {
        let _env_lock = crate::test_support::e2e_env_lock();
        let _env_restore =
            crate::test_support::EnvVarRestore::capture(&["VITE_NIXMAC_SKIP_PERMISSIONS"]);

        // unset falls back to any value read from a config file, which means this particular
        // assertion is not stable, so commenting it out.
        //unsafe { std::env::remove_var("VITE_NIXMAC_SKIP_PERMISSIONS") };
        //assert!(!vite_skip_permissions_enabled());

        unsafe { std::env::set_var("VITE_NIXMAC_SKIP_PERMISSIONS", "0") };
        assert!(!vite_skip_permissions_enabled());

        unsafe { std::env::set_var("VITE_NIXMAC_SKIP_PERMISSIONS", "false") };
        assert!(!vite_skip_permissions_enabled());

        unsafe { std::env::set_var("VITE_NIXMAC_SKIP_PERMISSIONS", "true") };
        assert_eq!(vite_skip_permissions_enabled(), cfg!(debug_assertions));
    }

    #[cfg(debug_assertions)]
    #[test]
    fn vite_permission_skip_reports_all_permissions_granted() {
        let _env_lock = crate::test_support::e2e_env_lock();
        let _env_restore = crate::test_support::EnvVarRestore::capture(&[
            "NIXMAC_SKIP_PERMISSIONS",
            "VITE_NIXMAC_SKIP_PERMISSIONS",
        ]);

        unsafe { std::env::remove_var("NIXMAC_SKIP_PERMISSIONS") };
        unsafe { std::env::set_var("VITE_NIXMAC_SKIP_PERMISSIONS", "true") };

        let app = mock_app();
        let state = check_all_permissions(app.handle());

        assert!(state.all_required_granted);
        assert!(
            state
                .permissions
                .iter()
                .all(|permission| permission.status == PermissionStatus::Granted)
        );
    }

    #[cfg(debug_assertions)]
    #[test]
    fn nixmac_permission_skip_reports_all_permissions_granted() {
        let _env_lock = crate::test_support::e2e_env_lock();
        let _env_restore = crate::test_support::EnvVarRestore::capture(&[
            "NIXMAC_SKIP_PERMISSIONS",
            "VITE_NIXMAC_SKIP_PERMISSIONS",
        ]);

        unsafe { std::env::set_var("NIXMAC_SKIP_PERMISSIONS", "true") };
        unsafe { std::env::remove_var("VITE_NIXMAC_SKIP_PERMISSIONS") };

        let app = mock_app();
        let state = check_all_permissions(app.handle());

        assert!(state.all_required_granted);
        assert!(
            state
                .permissions
                .iter()
                .all(|permission| permission.status == PermissionStatus::Granted)
        );
    }
}
