import { QueryClientProvider } from "@tanstack/react-query";
import { act, renderHook, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { queryClient } from "../test/render";
import { api, type ScanJob } from "./api";
import { useScan } from "./useScan";

vi.mock("./api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("./api")>();
  return { ...actual, api: { ...actual.api, startScan: vi.fn(), scanStatus: vi.fn() } };
});

const done: ScanJob = {
  running: false,
  done: 0,
  total: 0,
  current: null,
  last: null,
  error: null,
};

beforeEach(() => {
  vi.resetAllMocks();
  vi.mocked(api.startScan).mockResolvedValue({ started: true });
  vi.mocked(api.scanStatus).mockResolvedValue(done);
});

function scan() {
  const client = queryClient();
  const wrapper = ({ children }: { children: ReactNode }) => (
    <QueryClientProvider client={client}>{children}</QueryClientProvider>
  );
  return { client, ...renderHook(() => useScan(), { wrapper }) };
}

describe("Reading new sessions", () => {
  it("reads again after a scan that was asked for too early", async () => {
    let finish = (_: ScanJob) => {};
    vi.mocked(api.scanStatus).mockReturnValueOnce(
      new Promise((resolve) => {
        finish = resolve;
      }),
    );
    const { result } = scan();
    await waitFor(() => expect(api.scanStatus).toHaveBeenCalledTimes(1));
    // Such as Codex, turned on while the first scan runs.
    const asked = act(() => Promise.all([result.current.rescan(), result.current.rescan()]));
    expect(api.startScan).toHaveBeenCalledTimes(1);
    finish(done);
    await asked;
    expect(api.startScan).toHaveBeenCalledTimes(2);
    expect(result.current.scanning).toBe(false);
  });

  it("starts its own after somebody else's, which may have begun too early", async () => {
    vi.mocked(api.startScan).mockResolvedValueOnce({ started: false });
    const { result } = scan();
    await waitFor(() => expect(api.startScan).toHaveBeenCalledTimes(2));
    await waitFor(() => expect(result.current.scanning).toBe(false));
  });

  it("gives up on its own turn after a few", async () => {
    vi.mocked(api.startScan).mockResolvedValue({ started: false });
    const { result } = scan();
    await waitFor(() => expect(result.current.scanning).toBe(false));
    expect(api.startScan).toHaveBeenCalledTimes(3);
  });

  it("refreshes a hand-off", async () => {
    const { client, result } = scan();
    await waitFor(() => expect(result.current.scanning).toBe(false));
    client.setQueryData(["handoff", "7K2F"], {});
    await act(() => result.current.rescan());
    expect(client.getQueryState(["handoff", "7K2F"])?.isInvalidated).toBe(true);
  });
});
