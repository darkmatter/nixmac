//! Local GitHub CLI (`gh`) + SSH + Nix private-repo verification.
//!
//! Connecting the server-brokered GitHub App lets nixmac list and clone repos,
//! but local `nix build` and flake input fetches against private GitHub repos
//! require local `gh` / SSH authentication that works non-interactively for
//! Nix. This module probes local readiness, helps configure `~/.ssh/config` +
//! `gh auth setup-git`, and verifies end-to-end access by having `nix eval`
//! fetch a private repository over SSH.

use crate::shared_types::{
    ConfigureNixSshResult, GithubLocalAuthStatus, NixPrivateRepoVerifyResult,
};
use anyhow::{Context, Result, bail};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Probes local `gh` CLI authentication, non-interactive GitHub SSH auth,
/// `~/.ssh/config`, and private repos visible to `gh`.
pub fn probe_local_auth() -> GithubLocalAuthStatus {
    let path_env = crate::system::nix::get_nix_path();

    let gh_installed = Command::new("gh")
        .arg("--version")
        .env("PATH", &path_env)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);

    let (gh_authenticated, gh_login, gh_uses_ssh) = if gh_installed {
        probe_gh_auth(&path_env)
    } else {
        (false, None, false)
    };

    let (ssh_authenticated, ssh_login) = probe_ssh_github(&path_env);

    let ssh_config_ready = dirs::home_dir()
        .map(|home| ssh_config_has_github_host(&home.join(".ssh").join("config")))
        .unwrap_or(false);

    let private_repos = if gh_authenticated {
        list_private_repos_via_gh(&path_env)
    } else {
        Vec::new()
    };

    GithubLocalAuthStatus {
        gh_installed,
        gh_authenticated,
        gh_login,
        gh_uses_ssh,
        ssh_authenticated,
        ssh_login,
        ssh_config_ready,
        private_repos,
    }
}

fn probe_gh_auth(path_env: &str) -> (bool, Option<String>, bool) {
    let output = match Command::new("gh")
        .args(["auth", "status", "--hostname", "github.com"])
        .env("PATH", path_env)
        .output()
    {
        Ok(out) => out,
        Err(_) => return (false, None, false),
    };

    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    parse_gh_auth_status(&combined, output.status.success())
}

fn parse_gh_auth_status(output: &str, exit_ok: bool) -> (bool, Option<String>, bool) {
    let lower = output.to_ascii_lowercase();
    let authenticated = exit_ok && lower.contains("logged in to github.com");

    let login = output.lines().find_map(|line| {
        // Matches both:
        //   "Logged in to github.com account octocat (keyring)"
        //   "Logged in to github.com as octocat (...)"
        let trimmed = line.trim();
        let after_account = trimmed
            .split_once("account ")
            .map(|(_, rest)| rest)
            .or_else(|| trimmed.split_once("as ").map(|(_, rest)| rest))?;
        let handle = after_account
            .split_whitespace()
            .next()?
            .trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_');
        (!handle.is_empty()).then(|| handle.to_string())
    });

    let uses_ssh = output.lines().any(|line| {
        let l = line.to_ascii_lowercase();
        (l.contains("git operations protocol") || l.contains("git_protocol"))
            && l.contains("ssh")
    });

    (authenticated, login, uses_ssh)
}

fn probe_ssh_github(path_env: &str) -> (bool, Option<String>) {
    let output = match Command::new("ssh")
        .args([
            "-T",
            "-o",
            "BatchMode=yes",
            "-o",
            "ConnectTimeout=10",
            "-o",
            "StrictHostKeyChecking=accept-new",
            "git@github.com",
        ])
        .env("PATH", path_env)
        .output()
    {
        Ok(out) => out,
        Err(_) => return (false, None),
    };

    // GitHub's `ssh -T git@github.com` always exits with code 1 even on
    // successful auth ("does not provide shell access"). Parse the greeting.
    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    parse_ssh_github_output(&combined)
}

fn parse_ssh_github_output(output: &str) -> (bool, Option<String>) {
    let lower = output.to_ascii_lowercase();
    if !lower.contains("successfully authenticated") {
        return (false, None);
    }

    let login = output.lines().find_map(|line| {
        let rest = line.trim().strip_prefix("Hi ")?;
        let user = rest.split('!').next()?.trim();
        (!user.is_empty()).then(|| user.to_string())
    });
    (true, login)
}

fn list_private_repos_via_gh(path_env: &str) -> Vec<String> {
    let output = match Command::new("gh")
        .args([
            "repo",
            "list",
            "--visibility",
            "private",
            "--limit",
            "10",
            "--json",
            "nameWithOwner",
        ])
        .env("PATH", path_env)
        .output()
    {
        Ok(out) if out.status.success() => out,
        _ => return Vec::new(),
    };

    #[derive(serde::Deserialize)]
    struct GhRepoItem {
        #[serde(rename = "nameWithOwner")]
        name_with_owner: String,
    }

    serde_json::from_slice::<Vec<GhRepoItem>>(&output.stdout)
        .map(|items| items.into_iter().map(|i| i.name_with_owner).collect())
        .unwrap_or_default()
}

fn ssh_config_has_github_host(config_path: &Path) -> bool {
    let Ok(contents) = fs::read_to_string(config_path) else {
        return false;
    };
    contents.lines().any(|line| {
        let trimmed = line.trim();
        if trimmed.starts_with('#') {
            return false;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(keyword) = parts.next() else {
            return false;
        };
        keyword.eq_ignore_ascii_case("host") && parts.any(|host| host == "github.com")
    })
}

fn detect_default_ssh_key(ssh_dir: &Path) -> Option<PathBuf> {
    ["id_ed25519", "id_ecdsa", "id_rsa"]
        .into_iter()
        .map(|name| ssh_dir.join(name))
        .find(|path| path.is_file())
}

fn ensure_github_ssh_config_in_dir(ssh_dir: &Path) -> Result<bool> {
    fs::create_dir_all(ssh_dir)
        .with_context(|| format!("Failed to create SSH directory {}", ssh_dir.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(ssh_dir, fs::Permissions::from_mode(0o700));
    }

    let config_path = ssh_dir.join("config");
    if ssh_config_has_github_host(&config_path) {
        return Ok(false);
    }

    let mut existing = fs::read_to_string(&config_path).unwrap_or_default();
    if !existing.is_empty() && !existing.ends_with('\n') {
        existing.push('\n');
    }

    let identity_line = detect_default_ssh_key(ssh_dir)
        .and_then(|p| p.file_name().map(|n| format!("  IdentityFile ~/.ssh/{}\n", n.to_string_lossy())))
        .unwrap_or_default();

    let block = format!(
        "\n# Added by nixmac for non-interactive GitHub & Nix SSH access\n\
         Host github.com\n\
         \x20 HostName github.com\n\
         \x20 User git\n\
         \x20 AddKeysToAgent yes\n\
         \x20 UseKeychain yes\n\
         {identity_line}"
    );
    existing.push_str(&block);

    fs::write(&config_path, existing)
        .with_context(|| format!("Failed to update {}", config_path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&config_path, fs::Permissions::from_mode(0o600));
    }
    Ok(true)
}

/// Configures local SSH defaults (`~/.ssh/config` + macOS keychain agent load
/// + `gh auth setup-git`) so non-interactive Nix SSH fetches against GitHub
/// succeed without prompts.
pub fn configure_nix_ssh() -> Result<ConfigureNixSshResult> {
    let home = dirs::home_dir().context("Could not determine home directory")?;
    let ssh_dir = home.join(".ssh");
    let path_env = crate::system::nix::get_nix_path();

    let added_config = ensure_github_ssh_config_in_dir(&ssh_dir)?;

    if let Some(key_path) = detect_default_ssh_key(&ssh_dir) {
        // Non-interactive best-effort load into macOS ssh-agent/keychain.
        let _ = Command::new("ssh-add")
            .arg("--apple-use-keychain")
            .arg(&key_path)
            .env("PATH", &path_env)
            .env("SSH_ASKPASS_REQUIRE", "never")
            .output();
    }

    let _ = Command::new("gh")
        .args(["config", "set", "git_protocol", "ssh", "--host", "github.com"])
        .env("PATH", &path_env)
        .output();
    let _ = Command::new("gh")
        .args(["auth", "setup-git", "--hostname", "github.com"])
        .env("PATH", &path_env)
        .output();

    let message = if added_config {
        "Added a github.com entry to ~/.ssh/config and configured GitHub CLI for SSH."
    } else {
        "Verified ~/.ssh/config already includes github.com and refreshed GitHub CLI SSH settings."
    };

    Ok(ConfigureNixSshResult {
        ok: true,
        message: message.to_string(),
    })
}

/// Validates a strict `owner/repo` GitHub repository slug.
pub fn validate_owner_repo(raw: &str) -> Result<String> {
    let trimmed = raw
        .trim()
        .trim_start_matches("https://github.com/")
        .trim_start_matches("http://github.com/")
        .trim_start_matches("git@github.com:")
        .trim_start_matches("ssh://git@github.com/")
        .trim_start_matches("github:")
        .trim_end_matches(".git")
        .trim_end_matches('/');

    let Some((owner, repo)) = trimmed.split_once('/') else {
        bail!("Enter a GitHub repository in owner/repo format.");
    };

    if repo.contains('/') || owner.is_empty() || repo.is_empty() {
        bail!("Enter a GitHub repository in owner/repo format.");
    }

    let valid_part = |s: &str| {
        !s.starts_with('-')
            && s != "."
            && s != ".."
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };

    if !valid_part(owner) || !valid_part(repo) {
        bail!("Repository reference '{trimmed}' contains invalid characters.");
    }

    Ok(format!("{owner}/{repo}"))
}

fn build_nix_fetch_git_expr(owner_repo: &str) -> String {
    format!(
        "(builtins.fetchGit {{ url = \"ssh://git@github.com/{owner_repo}.git\"; shallow = true; }}).rev"
    )
}

/// Verifies that `nix` itself can authenticate over SSH and fetch a private
/// GitHub repository using `builtins.fetchGit`.
pub fn verify_nix_private_repo_access(repo_ref: &str) -> Result<NixPrivateRepoVerifyResult> {
    let owner_repo = validate_owner_repo(repo_ref)?;
    let expr = build_nix_fetch_git_expr(&owner_repo);
    let path_env = crate::system::nix::get_nix_path();

    let output = Command::new("nix")
        .args(["eval", "--impure", "--raw", "--expr", &expr])
        .env("PATH", &path_env)
        .env("NIX_CONFIG", "experimental-features = nix-command flakes")
        .env(
            "GIT_SSH_COMMAND",
            "ssh -o BatchMode=yes -o ConnectTimeout=15 -o StrictHostKeyChecking=accept-new",
        )
        .output()
        .context("Failed to execute `nix eval` to verify private repository access")?;

    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();

    if output.status.success() && !stdout.is_empty() {
        return Ok(NixPrivateRepoVerifyResult {
            ok: true,
            repo_ref: owner_repo.clone(),
            rev: Some(stdout.clone()),
            message: format!(
                "Verified: Nix fetched {owner_repo} over SSH (commit {}).",
                &stdout[..stdout.len().min(7)]
            ),
            error: None,
        });
    }

    let hint = if stderr.contains("Permission denied (publickey)") {
        "SSH key authentication failed. Authenticate with `gh auth login --hostname github.com --git-protocol ssh --web` or add your key with `ssh-add --apple-use-keychain ~/.ssh/id_ed25519`."
    } else if stderr.contains("Host key verification failed") {
        "GitHub's SSH host key is not trusted yet. Run `ssh -T git@github.com` in Terminal or click Configure Nix SSH."
    } else if stderr.contains("Repository not found") {
        "GitHub rejected access to that repository. Confirm your SSH key belongs to an account with access to this private repo."
    } else {
        "Nix could not fetch this private repository over SSH. Check the error below and retry."
    };

    Ok(NixPrivateRepoVerifyResult {
        ok: false,
        repo_ref: owner_repo,
        rev: None,
        message: hint.to_string(),
        error: (!stderr.is_empty()).then_some(stderr),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_gh_auth_status_ssh_and_https() {
        let ssh_out = "\
github.com
  ✓ Logged in to github.com account octocat (keyring)
  - Active account: true
  - Git operations protocol: ssh
  - Token: gho_****
";
        assert_eq!(
            parse_gh_auth_status(ssh_out, true),
            (true, Some("octocat".to_string()), true)
        );

        let https_out = "\
github.com
  ✓ Logged in to github.com as alice (/Users/alice/.config/gh/hosts.yml)
  - Git operations protocol: https
";
        assert_eq!(
            parse_gh_auth_status(https_out, true),
            (true, Some("alice".to_string()), false)
        );

        assert_eq!(
            parse_gh_auth_status("You are not logged into any GitHub hosts.", false),
            (false, None, false)
        );
    }

    #[test]
    fn parses_ssh_github_greeting() {
        let ok = "Hi octocat! You've successfully authenticated, but GitHub does not provide shell access.";
        assert_eq!(
            parse_ssh_github_output(ok),
            (true, Some("octocat".to_string()))
        );

        let denied = "git@github.com: Permission denied (publickey).";
        assert_eq!(parse_ssh_github_output(denied), (false, None));
    }

    #[test]
    fn validates_and_normalizes_owner_repo() {
        assert_eq!(
            validate_owner_repo("darkmatter/private-darwin").unwrap(),
            "darkmatter/private-darwin"
        );
        assert_eq!(
            validate_owner_repo("git@github.com:darkmatter/private-darwin.git").unwrap(),
            "darkmatter/private-darwin"
        );
        assert_eq!(
            validate_owner_repo("github:darkmatter/private-darwin").unwrap(),
            "darkmatter/private-darwin"
        );

        assert!(validate_owner_repo("invalid").is_err());
        assert!(validate_owner_repo("owner/repo/extra").is_err());
        assert!(validate_owner_repo("owner/repo;rm -rf /").is_err());
        assert!(validate_owner_repo("../etc/passwd").is_err());
        assert!(validate_owner_repo("-bad/repo").is_err());
    }

    #[test]
    fn writes_github_ssh_config_idempotently() {
        let dir = tempfile::tempdir().expect("tempdir");
        let ssh_dir = dir.path().join(".ssh");
        fs::create_dir_all(&ssh_dir).expect("mkdir");
        fs::write(ssh_dir.join("id_ed25519"), "dummy").expect("key");

        assert!(ensure_github_ssh_config_in_dir(&ssh_dir).expect("first write"));
        let content = fs::read_to_string(ssh_dir.join("config")).expect("read config");
        assert!(content.contains("Host github.com"));
        assert!(content.contains("UseKeychain yes"));
        assert!(content.contains("IdentityFile ~/.ssh/id_ed25519"));
        assert!(ssh_config_has_github_host(&ssh_dir.join("config")));

        // Second call must not duplicate the Host block.
        assert!(!ensure_github_ssh_config_in_dir(&ssh_dir).expect("second write"));
    }

    #[test]
    fn builds_shallow_ssh_fetch_git_expr() {
        let expr = build_nix_fetch_git_expr("darkmatter/nix-config");
        assert_eq!(
            expr,
            "(builtins.fetchGit { url = \"ssh://git@github.com/darkmatter/nix-config.git\"; shallow = true; }).rev"
        );
    }
}
