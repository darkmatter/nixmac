//! Whether this app is a test copy that CI built from a pull request.
//!
//! CI gives such a copy its own bundle identifier (see
//! `ops/scripts/release/build-pr-app.sh`), so macOS keeps it apart from the
//! installed nixmac: its own data folder, permissions and single-instance lock.
//! The privileged helper and the updater are not keyed by identifier. A copy
//! that used them would replace the installed app's helper, or replace itself
//! with the released app, so the code that owns each one asks here first.

use tauri::{AppHandle, Runtime};

const IDENTIFIER_PREFIX: &str = "com.darkmatter.nixmac.pr";

pub fn is_pull_request_build<R: Runtime>(app: &AppHandle<R>) -> bool {
    app.config().identifier.starts_with(IDENTIFIER_PREFIX)
}
