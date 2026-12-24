//! LLM-powered diagnosis for failed nix-darwin builds.
//!
//! When a build fails (during onboarding or ordinary rebuilds), this module
//! gathers the error summary and recent build transcript tail, calls the user's
//! configured LLM provider, and returns specific, actionable guidance instead
//! of generic static troubleshooting tips.

use crate::shared_types::{BuildFailureDiagnosis, BuildFailureStep};
use anyhow::Result;
use serde::Deserialize;
use tauri::AppHandle;

const MAX_LOG_LINES: usize = 200;
const MAX_LOG_CHARS: usize = 12_000;

const DIAGNOSE_SYSTEM_PROMPT: &str = r#"You are a nix-darwin and Nix troubleshooting assistant inside the nixmac macOS desktop app.
Analyze the failed nix-darwin build output and return ONLY valid JSON matching this exact schema:
{
  "summary": "1-2 sentence plain-English explanation of what went wrong in this specific build.",
  "likelyCause": "Concise root cause naming the exact file, option, package, flake input, or error from the log.",
  "steps": [
    {
      "title": "Short actionable step title",
      "detail": "Concrete instruction referencing the exact file, option, package, or setting from the build log.",
      "command": "Optional exact shell command to run, or null if not needed"
    }
  ],
  "canAutoFix": true
}

Rules:
- Be concrete and specific to the actual build output. Never give generic filler advice that does not apply to the log.
- Provide 1 to 4 concise, ordered steps.
- Set "canAutoFix" to true when editing the user's Nix configuration files can resolve the error (typos, missing attributes, broken options, package renames, syntax errors, module conflicts), and false for external/system issues (network outages, macOS permissions, disk full, SSH auth).
- Return raw JSON only with no markdown commentary outside the JSON object."#;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawDiagnosis {
    summary: Option<String>,
    likely_cause: Option<String>,
    #[serde(default)]
    steps: Vec<RawDiagnosisStep>,
    can_auto_fix: Option<bool>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawDiagnosisStep {
    title: Option<String>,
    detail: Option<String>,
    command: Option<String>,
}

fn truncate_log_tail(log_text: &str) -> String {
    let trimmed = log_text.trim();
    if trimmed.len() <= MAX_LOG_CHARS {
        return trimmed.to_string();
    }
    let start = trimmed.len().saturating_sub(MAX_LOG_CHARS);
    // Align to a UTF-8 char boundary so slicing never panics.
    let boundary = trimmed
        .char_indices()
        .map(|(i, _)| i)
        .find(|&i| i >= start)
        .unwrap_or(trimmed.len());
    trimmed[boundary..].to_string()
}

fn build_diagnosis_user_prompt(
    error_message: Option<&str>,
    error_type: Option<&str>,
    host_attr: Option<&str>,
    config_dir: Option<&str>,
    log_tail: &str,
) -> String {
    let mut prompt = String::from("A nix-darwin build failed. Diagnose the exact error and explain how to fix it.\n\n");
    if let Some(host) = host_attr.filter(|s| !s.trim().is_empty()) {
        prompt.push_str(&format!("Host configuration: {host}\n"));
    }
    if let Some(dir) = config_dir.filter(|s| !s.trim().is_empty()) {
        prompt.push_str(&format!("Config directory: {dir}\n"));
    }
    if let Some(kind) = error_type.filter(|s| !s.trim().is_empty()) {
        prompt.push_str(&format!("Classified error type: {kind}\n"));
    }
    if let Some(msg) = error_message.filter(|s| !s.trim().is_empty()) {
        prompt.push_str(&format!("Error summary:\n{msg}\n\n"));
    }
    let bounded_log = truncate_log_tail(log_tail);
    if !bounded_log.is_empty() {
        prompt.push_str(&format!("Build log tail:\n```\n{bounded_log}\n```\n"));
    }
    prompt
}

fn extract_json_object(raw: &str) -> &str {
    let trimmed = raw.trim();
    let without_fence = trimmed
        .strip_prefix("```json")
        .or_else(|| trimmed.strip_prefix("```"))
        .map(|rest| rest.trim().strip_suffix("```").unwrap_or(rest).trim())
        .unwrap_or(trimmed);

    if let (Some(start), Some(end)) = (without_fence.find('{'), without_fence.rfind('}'))
        && start <= end
    {
        return &without_fence[start..=end];
    }
    without_fence
}

fn parse_diagnosis_response(raw: &str, fallback_can_auto_fix: bool) -> BuildFailureDiagnosis {
    let candidate = extract_json_object(raw);
    if let Ok(parsed) = serde_json::from_str::<RawDiagnosis>(candidate) {
        let summary = parsed
            .summary
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "The build failed with a Nix configuration error.".to_string());
        let likely_cause = parsed
            .likely_cause
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| summary.clone());
        let steps: Vec<BuildFailureStep> = parsed
            .steps
            .into_iter()
            .filter_map(|step| {
                let title = step.title.map(|s| s.trim().to_string()).unwrap_or_default();
                let detail = step.detail.map(|s| s.trim().to_string()).unwrap_or_default();
                if title.is_empty() && detail.is_empty() {
                    return None;
                }
                let command = step
                    .command
                    .map(|c| c.trim().to_string())
                    .filter(|c| !c.is_empty());
                Some(BuildFailureStep {
                    title: if title.is_empty() {
                        "Suggested fix".to_string()
                    } else {
                        title.clone()
                    },
                    detail: if detail.is_empty() { title } else { detail },
                    command,
                })
            })
            .take(4)
            .collect();

        return BuildFailureDiagnosis {
            summary,
            likely_cause,
            steps,
            can_auto_fix: parsed.can_auto_fix.unwrap_or(fallback_can_auto_fix),
        };
    }

    // Fallback when a model ignores JSON formatting: still surface its actual
    // analysis verbatim instead of discarding it.
    let prose = raw.trim();
    let summary = prose
        .lines()
        .find(|line| !line.trim().is_empty())
        .map(str::trim)
        .unwrap_or("AI analyzed the build failure.")
        .to_string();
    BuildFailureDiagnosis {
        summary: summary.clone(),
        likely_cause: summary,
        steps: if prose.is_empty() {
            Vec::new()
        } else {
            vec![BuildFailureStep {
                title: "AI analysis".to_string(),
                detail: prose.to_string(),
                command: None,
            }]
        },
        can_auto_fix: fallback_can_auto_fix,
    }
}

/// Calls the configured LLM provider to diagnose a failed nix-darwin build and
/// propose concrete fix steps.
pub async fn diagnose_build_failure(
    app: &AppHandle,
    error_message: Option<String>,
    error_type: Option<String>,
    log_lines: Option<Vec<String>>,
) -> Result<BuildFailureDiagnosis> {
    let provider = crate::ai::providers::create_diagnostic_provider(app)?;

    let file_tail = crate::rebuild::read_latest_rebuild_log_tail(MAX_LOG_LINES).unwrap_or_default();
    let log_tail = if !file_tail.trim().is_empty() {
        file_tail
    } else if let Some(lines) = log_lines {
        let start = lines.len().saturating_sub(MAX_LOG_LINES);
        lines[start..].join("\n")
    } else {
        String::new()
    };

    let host_attr = crate::storage::store::get_host_attr(app).ok().flatten();
    let config_dir = crate::storage::store::get_config_dir(app).ok();

    let user_prompt = build_diagnosis_user_prompt(
        error_message.as_deref(),
        error_type.as_deref(),
        host_attr.as_deref(),
        config_dir.as_deref(),
        &log_tail,
    );

    let (content, _usage) = provider
        .json_completion(
            DIAGNOSE_SYSTEM_PROMPT,
            &user_prompt,
            1024,
            None,
            0.1,
            "diagnose-build-failure",
        )
        .await?;

    let fallback_can_auto_fix = !matches!(
        error_type.as_deref(),
        Some(
            "full_disk_access"
                | "app_management"
                | "user_cancelled"
                | "authorization_denied"
                | "etc_clobber"
                | "activation_refused"
        )
    );

    Ok(parse_diagnosis_response(&content, fallback_can_auto_fix))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_structured_json_and_fenced_json_diagnosis() {
        let fenced = r#"```json
{
  "summary": "The package `ripgrep-typo` does not exist in nixpkgs.",
  "likelyCause": "undefined variable 'ripgrep-typo' at modules/packages.nix:14",
  "steps": [
    {
      "title": "Fix package name in modules/packages.nix",
      "detail": "Rename `ripgrep-typo` to `ripgrep` on line 14.",
      "command": null
    },
    {
      "title": "Retry the build",
      "detail": "Re-run nix build after saving.",
      "command": "nix flake check"
    }
  ],
  "canAutoFix": true
}
```"#;

        let diagnosis = parse_diagnosis_response(fenced, false);
        assert_eq!(
            diagnosis.summary,
            "The package `ripgrep-typo` does not exist in nixpkgs."
        );
        assert!(diagnosis.likely_cause.contains("modules/packages.nix:14"));
        assert_eq!(diagnosis.steps.len(), 2);
        assert_eq!(diagnosis.steps[0].command, None);
        assert_eq!(
            diagnosis.steps[1].command.as_deref(),
            Some("nix flake check")
        );
        assert!(diagnosis.can_auto_fix);
    }

    #[test]
    fn falls_back_gracefully_on_plain_prose_response() {
        let prose = "Your flake references `pkgs.fooBar` which was removed in nixpkgs unstable.";
        let diagnosis = parse_diagnosis_response(prose, true);
        assert_eq!(diagnosis.summary, prose);
        assert_eq!(diagnosis.steps.len(), 1);
        assert_eq!(diagnosis.steps[0].detail, prose);
        assert!(diagnosis.can_auto_fix);
    }

    #[test]
    fn builds_prompt_with_context_and_truncates_large_logs_safely() {
        let huge_log = "é".repeat(MAX_LOG_CHARS + 500);
        let prompt = build_diagnosis_user_prompt(
            Some("error: attribute 'foo' missing"),
            Some("evaluation_error"),
            Some("macbook-pro"),
            Some("/Users/demo/.darwin"),
            &huge_log,
        );
        assert!(prompt.contains("Host configuration: macbook-pro"));
        assert!(prompt.contains("Classified error type: evaluation_error"));
        assert!(prompt.contains("error: attribute 'foo' missing"));
        assert!(prompt.len() < MAX_LOG_CHARS + 1000);
    }
}
