"use client";

import { Button } from "@/components/ui/button";
import type { BuildFailureDiagnosis } from "@/ipc/types";
import { client } from "@/lib/orpc";
import { cn } from "@/lib/utils";
import {
  Check,
  CheckCircle2,
  CircleAlert,
  Copy,
  Loader2,
  RefreshCw,
  Sparkles,
  Wrench,
} from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";

interface BuildFailureHelpProps {
  /** Classified failure message, when available. */
  errorMessage?: string | null;
  /** Classified backend error code (`RebuildErrorType`), when available. */
  errorType?: string | null;
  /** Raw build log lines to pass as fallback context if no on-disk log exists. */
  rawLines: string[];
  /** Whether an LLM inference provider is configured. */
  hasInference: boolean;
  /** Whether nixmac's AI evolve agent can auto-fix this failure class. */
  canFixWithAi?: boolean;
  /** Callback to run automated AI fix on the Nix configuration. */
  onFixWithAi?: () => void | Promise<void>;
  /** True while an automated AI fix run is in flight. */
  isFixingWithAi?: boolean;
  /** Error surfaced if automated AI fix failed. */
  fixError?: string | null;
  /** Confirmation message once automated AI fix applied edits. */
  fixCompleteMessage?: string | null;
  /** Visual chrome variant: `"card"` for onboarding BuildStep, `"overlay"` for RebuildOverlayPanel. */
  variant?: "card" | "overlay";
}

function CopyCommandBadge({ command, overlay }: { command: string; overlay: boolean }) {
  const [copied, setCopied] = useState(false);

  async function handleCopy() {
    try {
      await navigator.clipboard.writeText(command);
      setCopied(true);
      setTimeout(() => setCopied(false), 2000);
    } catch {
      // Clipboard may be unavailable; command remains selectable.
    }
  }

  return (
    <div
      className={cn(
        "mt-1.5 flex items-center gap-2 rounded-md border px-2 py-1",
        overlay ? "border-white/10 bg-black/40" : "border-border bg-background",
      )}
    >
      <code
        className={cn(
          "min-w-0 flex-1 overflow-x-auto whitespace-nowrap font-mono text-[11px]",
          overlay ? "text-zinc-200" : "text-foreground",
        )}
      >
        {command}
      </code>
      <button
        type="button"
        onClick={handleCopy}
        aria-label={copied ? "Command copied" : "Copy command"}
        className={cn(
          "shrink-0 rounded p-0.5 transition-colors",
          overlay ? "text-zinc-400 hover:text-white" : "text-muted-foreground hover:text-foreground",
        )}
      >
        {copied ? (
          <Check className="size-3.5 text-success" aria-hidden="true" />
        ) : (
          <Copy className="size-3.5" aria-hidden="true" />
        )}
      </button>
    </div>
  );
}

/**
 * Calls the configured LLM (`darwin.diagnoseBuildFailure`) when a build fails
 * and renders specific, log-backed diagnosis and fix steps alongside an
 * optional automated "Fix with AI" trigger.
 */
export function BuildFailureHelp({
  errorMessage,
  errorType,
  rawLines,
  hasInference,
  canFixWithAi = false,
  onFixWithAi,
  isFixingWithAi = false,
  fixError = null,
  fixCompleteMessage = null,
  variant = "card",
}: BuildFailureHelpProps) {
  const overlay = variant === "overlay";
  const [diagnosis, setDiagnosis] = useState<BuildFailureDiagnosis | null>(null);
  const [loading, setLoading] = useState(false);
  const [diagnosisError, setDiagnosisError] = useState<string | null>(null);
  const requestSeq = useRef(0);
  const rawLinesRef = useRef(rawLines);
  rawLinesRef.current = rawLines;

  // Stable key for a distinct failure so streaming log updates don't spam the LLM.
  const failureKey = `${errorType ?? ""}::${errorMessage ?? ""}::${rawLines.length > 0 ? rawLines[rawLines.length - 1] : ""}`;

  const runDiagnosis = useCallback(async () => {
    const seq = ++requestSeq.current;
    setLoading(true);
    setDiagnosisError(null);
    try {
      const result = await client.darwin.diagnoseBuildFailure({
        errorMessage: errorMessage ?? null,
        errorType: errorType ?? null,
        logLines: rawLinesRef.current.slice(-200),
      });
      if (requestSeq.current !== seq) return;
      setDiagnosis(result);
    } catch (error: unknown) {
      if (requestSeq.current !== seq) return;
      setDiagnosisError(error instanceof Error ? error.message : String(error));
    } finally {
      if (requestSeq.current === seq) {
        setLoading(false);
      }
    }
  }, [errorMessage, errorType]);

  useEffect(() => {
    if (!hasInference) {
      setDiagnosis(null);
      setDiagnosisError(null);
      setLoading(false);
      return;
    }
    void runDiagnosis();
  }, [hasInference, failureKey, runDiagnosis]);

  const showAutoFixButton =
    hasInference &&
    canFixWithAi &&
    Boolean(onFixWithAi) &&
    (diagnosis === null || diagnosis.canAutoFix);

  return (
    <div
      className={cn(
        "w-full rounded-xl border p-4 text-left",
        overlay
          ? "max-w-xl border-white/10 bg-white/5"
          : "mt-4 border-destructive/30 bg-destructive/5",
      )}
      data-testid="build-failure-help"
    >
      <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-2">
          <span
            className={cn(
              "flex size-7 shrink-0 items-center justify-center rounded-full",
              overlay ? "bg-teal-400/15 text-teal-200" : "bg-destructive/15 text-destructive",
            )}
          >
            {overlay ? (
              <Sparkles className="size-4" aria-hidden="true" />
            ) : (
              <CircleAlert className="size-4" aria-hidden="true" />
            )}
          </span>
          <div>
            <p className={cn("font-semibold text-sm", overlay && "text-white")}>
              {overlay ? "AI troubleshooting" : "Build failed — AI troubleshooting"}
            </p>
            <p className={cn("text-xs", overlay ? "text-zinc-400" : "text-muted-foreground")}>
              {overlay
                ? "Diagnosis generated from your build logs."
                : "Your Mac was not changed. Review the AI diagnosis below or let AI fix your config."}
            </p>
          </div>
        </div>

        <div className="flex items-center gap-2">
          {hasInference ? (
            <Button
              type="button"
              size="sm"
              variant="ghost"
              className={cn(overlay && "text-zinc-300 hover:bg-white/10 hover:text-white")}
              disabled={loading || isFixingWithAi}
              onClick={() => void runDiagnosis()}
            >
              <RefreshCw
                className={cn("size-3.5", loading && "animate-spin")}
                aria-hidden="true"
              />
              Re-analyze
            </Button>
          ) : null}
          {showAutoFixButton ? (
            <Button
              type="button"
              size="sm"
              className={cn(
                overlay && "bg-teal-400/15 text-teal-200 hover:bg-teal-400/25",
              )}
              disabled={isFixingWithAi}
              onClick={() => void onFixWithAi?.()}
            >
              {isFixingWithAi ? (
                <>
                  <Loader2 className="size-3.5 animate-spin" aria-hidden="true" />
                  Fixing with AI…
                </>
              ) : (
                <>
                  <Sparkles className="size-3.5" aria-hidden="true" />
                  Fix with AI
                </>
              )}
            </Button>
          ) : null}
        </div>
      </div>

      {fixCompleteMessage ? (
        <div className="mb-3 flex items-center gap-2 rounded-lg border border-success/30 bg-success/10 px-3 py-2 text-success text-xs">
          <CheckCircle2 className="size-4 shrink-0" aria-hidden="true" />
          <span>{fixCompleteMessage}</span>
        </div>
      ) : null}

      {fixError ? (
        <div className="mb-3 rounded-lg border border-destructive/30 bg-destructive/10 px-3 py-2 text-destructive text-xs">
          AI fix failed: {fixError}
        </div>
      ) : null}

      {!hasInference ? (
        <p className={cn("text-xs leading-relaxed", overlay ? "text-zinc-300" : "text-muted-foreground")}>
          Configure an AI provider in Settings (or below during setup) so nixmac can inspect the build log and help fix this failure automatically.
        </p>
      ) : loading && !diagnosis ? (
        <div
          className={cn(
            "flex items-center gap-2 rounded-lg border p-3 text-xs",
            overlay
              ? "border-white/10 bg-black/25 text-zinc-300"
              : "border-border bg-card text-muted-foreground",
          )}
        >
          <Loader2 className="size-4 animate-spin shrink-0" aria-hidden="true" />
          Analyzing build logs with AI…
        </div>
      ) : diagnosisError && !diagnosis ? (
        <div className="flex flex-col gap-2 rounded-lg border border-destructive/30 bg-destructive/10 p-3 text-xs text-destructive">
          <p>Could not analyze the build log with AI: {diagnosisError}</p>
          <div>
            <Button
              type="button"
              size="sm"
              variant="secondary"
              onClick={() => void runDiagnosis()}
            >
              Retry AI help
            </Button>
          </div>
        </div>
      ) : diagnosis ? (
        <div className="space-y-3">
          <div
            className={cn(
              "rounded-lg border p-3 text-xs leading-relaxed",
              overlay
                ? "border-white/10 bg-black/30 text-zinc-200"
                : "border-border bg-card text-foreground",
            )}
          >
            <p className="font-medium">{diagnosis.summary}</p>
            {diagnosis.likelyCause && diagnosis.likelyCause !== diagnosis.summary ? (
              <p className={cn("mt-1", overlay ? "text-zinc-400" : "text-muted-foreground")}>
                <span className="font-medium">Likely cause:</span> {diagnosis.likelyCause}
              </p>
            ) : null}
          </div>

          {diagnosis.steps.length > 0 ? (
            <ul className="flex flex-col gap-2">
              {diagnosis.steps.map((step, i) => (
                <li
                  key={`${i}-${step.title}`}
                  className={cn(
                    "flex gap-3 rounded-lg border p-3",
                    overlay ? "border-white/10 bg-black/25" : "border-border bg-card",
                  )}
                >
                  <Wrench
                    className={cn(
                      "mt-0.5 size-4 shrink-0",
                      overlay ? "text-zinc-400" : "text-muted-foreground",
                    )}
                    aria-hidden="true"
                  />
                  <div className="min-w-0 flex-1">
                    <p className={cn("font-medium text-xs sm:text-sm", overlay && "text-white")}>
                      {step.title}
                    </p>
                    <p
                      className={cn(
                        "text-pretty text-xs leading-relaxed",
                        overlay ? "text-zinc-300" : "text-muted-foreground",
                      )}
                    >
                      {step.detail}
                    </p>
                    {step.command ? (
                      <CopyCommandBadge command={step.command} overlay={overlay} />
                    ) : null}
                  </div>
                </li>
              ))}
            </ul>
          ) : null}
        </div>
      ) : null}
    </div>
  );
}
