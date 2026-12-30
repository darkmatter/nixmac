import { beforeEach, describe, expect, it, vi } from "vitest";

const { generateFrom, invalidateHistory } = vi.hoisted(() => ({
  generateFrom: vi.fn(),
  invalidateHistory: vi.fn(),
}));

vi.mock("@/lib/orpc", () => ({
  client: { history: { generateFrom } },
}));

vi.mock("@/viewmodel/history", () => ({ invalidateHistory }));

import { uiActions, useUiState } from "@nixmac/state";
import { clearSummarizeQueue, enqueueSummarize, summarizeQueueSize } from "./summarize-queue";

describe("enqueueSummarize", () => {
  beforeEach(() => {
    clearSummarizeQueue();
    uiActions.setState({ analyzingHistoryForHashes: new Set<string>() });
    generateFrom.mockReset();
    invalidateHistory.mockReset();
  });

  it("does not queue a second copy of the hash already in flight", async () => {
    let resolveRequest: (() => void) | undefined;
    generateFrom.mockImplementation(
      () =>
        new Promise<void>((resolve) => {
          resolveRequest = resolve;
        }),
    );

    enqueueSummarize([{ hash: "abc", priority: 0 }]);
    expect(generateFrom).toHaveBeenCalledTimes(1);
    expect(useUiState.getState().analyzingHistoryForHashes.has("abc")).toBe(true);

    // The lazy enqueuer re-runs while the request is in flight; the item
    // still needs summarizing until it lands, so it is offered again.
    enqueueSummarize([{ hash: "abc", priority: 0 }]);
    expect(summarizeQueueSize()).toBe(0);

    resolveRequest?.();
    await vi.waitFor(() => {
      expect(useUiState.getState().analyzingHistoryForHashes.has("abc")).toBe(false);
    });
    expect(generateFrom).toHaveBeenCalledTimes(1);
  });
});
