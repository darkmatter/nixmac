"use client";

import { Button } from "@/components/ui/button";
import { stepEyebrow } from "@/components/widget/onboarding/lib/onboarding";
import { StepShell } from "@/components/widget/onboarding/step-shell";
import { useHomebrewInstall } from "@/hooks/use-homebrew-install";
import { cn } from "@/lib/utils";
import { onboardingActions, useViewModel } from "@nixmac/state";
import { Beer, Check, CircleAlert, Loader2, RefreshCw, SkipForward } from "lucide-react";
import { useEffect, useRef, useState } from "react";

type HomebrewSetupPhase = "checking" | "missing" | "installing" | "failed" | "success";

function phaseLabel(installPhase: string | null | undefined): string {
  switch (installPhase) {
    case "command-line-tools":
      return "Waiting for macOS Command Line Tools…";
    case "downloading":
      return "Downloading official Homebrew installer…";
    case "installing":
      return "Installing Homebrew (confirm the macOS administrator prompt)…";
    default:
      return "Installing Homebrew…";
  }
}

export function HomebrewSetupStep() {
  const homebrewInstall = useViewModel((s) => s.homebrewInstall);
  const log = useViewModel((s) => s.homebrewLog);
  const { checkHomebrew, installHomebrew } = useHomebrewInstall();

  const [isChecking, setIsChecking] = useState(false);
  const [actionError, setActionError] = useState<string | null>(null);
  const logEndRef = useRef<HTMLDivElement>(null);

  const homebrewInstalled = homebrewInstall?.installed ?? null;
  const errorMessage = actionError ?? homebrewInstall?.lastError ?? null;

  const phase: HomebrewSetupPhase = homebrewInstall?.installing
    ? "installing"
    : homebrewInstalled === true
      ? "success"
      : isChecking
        ? "checking"
        : errorMessage
          ? "failed"
          : homebrewInstalled === null
            ? "checking"
            : "missing";

  useEffect(() => {
    if (homebrewInstalled !== null) return;
    let cancelled = false;
    setIsChecking(true);
    checkHomebrew()
      .catch((error: unknown) => {
        if (!cancelled) {
          setActionError(error instanceof Error ? error.message : String(error));
        }
      })
      .finally(() => {
        if (!cancelled) setIsChecking(false);
      });
    return () => {
      cancelled = true;
    };
  }, [homebrewInstalled, checkHomebrew]);

  useEffect(() => {
    logEndRef.current?.scrollIntoView?.({ block: "end" });
  }, [log]);

  async function handleRecheck() {
    setActionError(null);
    setIsChecking(true);
    try {
      await checkHomebrew();
    } catch (error: unknown) {
      setActionError(error instanceof Error ? error.message : String(error));
    } finally {
      setIsChecking(false);
    }
  }

  async function handleInstall() {
    setActionError(null);
    try {
      await installHomebrew();
    } catch (error: unknown) {
      setActionError(error instanceof Error ? error.message : String(error));
    }
  }

  const handleSkip = () => onboardingActions.setHomebrewSkipped(true);

  const skipButton = (
    <Button variant="ghost" onClick={handleSkip}>
      <SkipForward className="size-4" aria-hidden="true" />
      Skip for now
    </Button>
  );

  const footer =
    phase === "checking" || phase === "installing" ? (
      skipButton
    ) : phase === "missing" || phase === "failed" ? (
      <>
        {skipButton}
        <Button variant="secondary" onClick={handleRecheck} disabled={isChecking}>
          <RefreshCw className="size-4" aria-hidden="true" />
          Check again
        </Button>
        <Button onClick={handleInstall}>
          <Beer className="size-4" aria-hidden="true" />
          {phase === "failed" ? "Try again" : "Install Homebrew"}
        </Button>
      </>
    ) : undefined;

  return (
    <StepShell
      eyebrow={stepEyebrow("homebrew-setup")}
      title="Install Homebrew"
      description="Homebrew lets nixmac manage macOS apps (casks) and CLI tools alongside Nix. Install the official Apple-signed Homebrew package below, or skip for now and add it later."
      footer={footer}
    >
      <div className="rounded-xl border border-border bg-card p-4">
        {phase === "checking" && (
          <div className="flex items-center justify-center gap-2 py-4 text-muted-foreground text-sm">
            <Loader2 className="size-4 animate-spin" aria-hidden="true" />
            Checking for Homebrew…
          </div>
        )}

        {(phase === "missing" || phase === "failed") && (
          <div className="space-y-3">
            <div className="flex items-center gap-3">
              <span
                className={cn(
                  "flex size-7 shrink-0 items-center justify-center rounded-full",
                  phase === "failed"
                    ? "bg-destructive/15 text-destructive"
                    : "bg-muted text-muted-foreground",
                )}
                aria-hidden="true"
              >
                {phase === "failed" ? (
                  <CircleAlert className="size-4" />
                ) : (
                  <Beer className="size-4" />
                )}
              </span>
              <div className="min-w-0">
                <p className="font-medium text-sm">Homebrew was not found on this Mac</p>
                <p className="text-muted-foreground text-xs">
                  Click Install Homebrew to download and verify the official signed installer.
                </p>
              </div>
            </div>
            {phase === "failed" && errorMessage ? (
              <p className="rounded-md bg-destructive/10 p-3 text-destructive text-xs leading-5">
                {errorMessage}
              </p>
            ) : null}
          </div>
        )}

        {phase === "installing" && (
          <div className="space-y-3">
            <div className="flex items-center gap-2 text-muted-foreground text-sm">
              <Loader2 className="size-4 animate-spin" aria-hidden="true" />
              {phaseLabel(homebrewInstall?.installPhase)}
            </div>
            <div className="max-h-48 overflow-y-auto rounded-md bg-muted/50 p-3 font-mono text-muted-foreground text-xs leading-5">
              {log.length === 0 ? (
                <span className="opacity-60">Starting installer…</span>
              ) : (
                log.map((line, i) => (
                  <div key={`${i}-${line.slice(0, 24)}`} className="whitespace-pre-wrap break-all">
                    {line}
                  </div>
                ))
              )}
              <div ref={logEndRef} />
            </div>
          </div>
        )}

        {phase === "success" && (
          <div className="flex items-center justify-center gap-2 py-4 text-sm text-success">
            <Check className="size-5" aria-hidden="true" />
            Homebrew is installed
          </div>
        )}
      </div>
    </StepShell>
  );
}
