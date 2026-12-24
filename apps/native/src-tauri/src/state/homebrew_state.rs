//! Last-known Homebrew installation status.
//!
//! The system is the source of truth (probed via `brew --version`), so this
//! cell is NOT persisted across launches. The installer records phase
//! transitions here so leaving and returning to the onboarding step preserves
//! live progress.

use tauri::{AppHandle, Manager, Runtime};

use crate::observable::Observable;
use crate::shared_types::HomebrewInstallState;

pub const HOMEBREW_INSTALL_STATE_CHANGED_EVENT: &str = "homebrew_install_state_changed";

pub const PHASE_COMMAND_LINE_TOOLS: &str = "command-line-tools";
pub const PHASE_DOWNLOADING: &str = "downloading";
pub const PHASE_INSTALLING: &str = "installing";

pub fn load_observable<R: Runtime>(app: &AppHandle<R>) -> Observable<HomebrewInstallState> {
    Observable::new(HomebrewInstallState::default())
        .emit_to(app, HOMEBREW_INSTALL_STATE_CHANGED_EVENT)
}

/// Read the last-known Homebrew installation status.
pub fn get<R: Runtime>(app: &AppHandle<R>) -> HomebrewInstallState {
    app.state::<Observable<HomebrewInstallState>>()
        .read_sync()
        .clone()
}

/// Mutate the cell; subscribers fire (and `homebrew_install_state_changed`
/// emits) only when the value actually changed.
pub fn update<R: Runtime>(app: &AppHandle<R>, f: impl FnOnce(&mut HomebrewInstallState)) {
    let observable = app.state::<Observable<HomebrewInstallState>>();
    let mut next = observable.read_sync().clone();
    f(&mut next);
    if *observable.read_sync() == next {
        return;
    }
    *observable.write_sync() = next;
}

/// Mark a Homebrew install run as in flight.
pub fn record_install_start<R: Runtime>(app: &AppHandle<R>) {
    update(app, |state| {
        state.installing = true;
        state.install_phase = Some(PHASE_DOWNLOADING.to_string());
        state.last_error = None;
    });
}

/// Update the active installer phase.
pub fn record_phase<R: Runtime>(app: &AppHandle<R>, phase: &str) {
    update(app, |state| {
        state.install_phase = Some(phase.to_string());
    });
}

/// Record the outcome of an install run.
pub fn record_install_end<R: Runtime>(
    app: &AppHandle<R>,
    installed: bool,
    error: Option<String>,
) {
    update(app, |state| {
        state.installing = false;
        state.install_phase = None;
        state.installed = Some(installed);
        state.last_error = error;
    });
}
