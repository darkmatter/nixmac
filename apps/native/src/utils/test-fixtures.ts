import type {
	GlobalPreferences,
	HomebrewInstallState,
	NixInstallState,
	OnboardingState,
	Permission,
	PermissionsState,
	RebuildStatus,
} from "@/ipc/types";
import { HELPER_PERMISSION_ID } from "@/lib/permissions";
import { viewModelActions } from "@nixmac/state";

/**
 * Full `GlobalPreferences` value for tests and stories. Matches the backend
 * defaults; override only the fields a scenario cares about.
 */
export function makeGlobalPreferences(
	overrides: Partial<GlobalPreferences> = {},
): GlobalPreferences {
	return {
		hostAttr: null,
		configDir: null,
		repoRoot: null,
		sendDiagnostics: true,
		diagnosticsNoticeAcknowledged: true,
		evolveProvider: null,
		evolveModel: null,
		evolveModels: {},
		summaryProvider: null,
		summaryModel: null,
		summaryModels: {},
		ollamaApiBaseUrl: null,
		openaiCompatibleApiBaseUrl: null,
		confirmBuild: true,
		confirmClear: true,
		confirmRollback: true,
		autoSummarizeOnFocus: false,
		scanHomebrewOnStartup: true,
		defaultToDiffTab: false,
		experimentalSpinningMascot: false,
		experimentalStreamingEvolve: false,
		developerMode: false,
		pinnedVersion: null,
		updateChannel: "stable",
		gitAutoUpdate: "off",
		featureFlagOverrides: null,
		pendingImportDir: null,
		autoFormatNixFiles: false,
		helperPreference: "unset",
		...overrides,
	};
}

/**
 * Full `OnboardingState` value for tests and stories; defaults to a fresh
 * (never-onboarded) profile. Matches the backend defaults; override the
 * fields a scenario cares about — `makeCompletedOnboardingState` for the
 * common "finished user" shape.
 */
export function makeOnboardingState(
	overrides: Partial<OnboardingState> = {},
): OnboardingState {
	return {
		completedAt: null,
		macScannedAt: null,
		loginDecided: false,
		lastBuildAt: null,
		provisionalConfigDir: null,
		...overrides,
	};
}

/** Onboarding state of a user who completed the wizard. */
export function makeCompletedOnboardingState(
	overrides: Partial<OnboardingState> = {},
): OnboardingState {
	return makeOnboardingState({
		completedAt: 1751967600,
		macScannedAt: 1751967000,
		loginDecided: true,
		lastBuildAt: 1751967300,
		...overrides,
	});
}

/** All-granted permissions snapshot for tests and stories. */
export function makeGrantedPermissions(): PermissionsState {
	return {
		permissions: [],
		allRequiredGranted: true,
		checkedAt: Date.now(),
	};
}

/** Fully installed nix/darwin-rebuild snapshot for tests and stories. */
export function makeNixInstallState(
	overrides: Partial<NixInstallState> = {},
): NixInstallState {
	return {
		installed: true,
		darwinRebuildAvailable: true,
		installing: false,
		installPhase: null,
		prefetching: false,
		lastError: null,
		...overrides,
	};
}

/** Installed Homebrew onboarding snapshot for tests and stories. */
export function makeHomebrewInstallState(
	overrides: Partial<HomebrewInstallState> = {},
): HomebrewInstallState {
	return {
		installed: true,
		installing: false,
		installPhase: null,
		lastError: null,
		...overrides,
	};
}

/** Idle rebuild status for tests and stories; override per scenario. */
export function makeRebuildStatus(
	overrides: Partial<RebuildStatus> = {},
): RebuildStatus {
	return {
		isRunning: false,
		success: null,
		exitCode: null,
		errorType: null,
		errorMessage: null,
		systemUntouched: null,
		...overrides,
	};
}

/**
 * What the backend reports while macOS holds the helper registration for
 * approval in Login Items. Declared once so a copy change edits one fixture,
 * not every test that mentions the sentence.
 */
export const APPROVE_IN_LOGIN_ITEMS =
	"Approve nixmac in System Settings → General → Login Items & Extensions to finish enabling the unattended sync helper.";

/**
 * The helper permission row while macOS holds the registration for approval.
 * Override the fields a scenario cares about.
 */
export function makeHelperRow(overrides: Partial<Permission> = {}): Permission {
	return {
		id: HELPER_PERMISSION_ID,
		name: "Unattended Sync Helper",
		description: "",
		required: true,
		canRequestProgrammatically: false,
		status: "pending",
		instructions: APPROVE_IN_LOGIN_ITEMS,
		...overrides,
	};
}

/**
 * Seed the ViewModel with the Storybook/test bypass invariants: permissions
 * granted, Nix installed with nix-darwin available, a demo config selected,
 * and the onboarding completion latch set — so a widget mounted inside a
 * story never falls into the onboarding flow. Story-level seeding (which
 * runs after this) can still override any field.
 */
export function seedViewModelBypass(): void {
	const current = viewModelActions.getState();
	viewModelActions.setState({
		permissions: makeGrantedPermissions(),
		permissionsHydrated: true,
		nixInstall: makeNixInstallState(),
		onboardingState: current.onboardingState ?? makeCompletedOnboardingState(),
		preferences:
			current.preferences ??
			makeGlobalPreferences({
				hostAttr: "Demo-MacBook-Pro",
				configDir: "/Users/demo/.darwin",
				repoRoot: "/Users/demo/.darwin",
			}),
		hosts:
			current.hosts.length > 0
				? current.hosts
				: ["Demo-MacBook-Pro", "Work-MacBook"],
	});
}
