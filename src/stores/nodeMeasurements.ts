import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { create } from "zustand";

export type MeasureKind = "tcp" | "delay" | "download";
interface Sample { value?: number; error?: string; time: number }
type Results = Record<string, Partial<Record<MeasureKind, Sample>>>;
interface Job { id: string; subscription: string; name: string; kind: MeasureKind; index: number; count: number; speed?: number }
interface State {
  results: Results;
  job: Job | null;
  stopping: boolean;
  run: (subscription: string, names: string[], kind: MeasureKind) => Promise<void>;
  stop: () => Promise<void>;
}

const cacheKey = "wingate-node-measurements-v1";
export const resultKey = (subscription: string, name: string) => JSON.stringify([subscription, name]);
function readResults(): Results {
  try { return JSON.parse(localStorage.getItem(cacheKey) || "{}") || {}; } catch { return {}; }
}

export const useNodeMeasurements = create<State>((set, get) => ({
  results: readResults(), job: null, stopping: false,
  run: async (subscription, names, kind) => {
    if (get().job || !subscription || !names.length) return;
    const job = { id: crypto.randomUUID(), subscription, name: names[0], kind, index: 1, count: names.length };
    set({ job, stopping: false });
    let unsubscribe: (() => void) | undefined;
    try {
      if (kind === "download") {
        unsubscribe = await listen<{id: string; speed: number}>("node-test-progress", ({ payload }) => {
          const active = get().job;
          if (active && payload.id === active.id) set({ job: { ...active, speed: payload.speed } });
        });
      }
      for (const [i, name] of names.entries()) {
        if (get().stopping) break;
        const id = crypto.randomUUID();
        set({ job: { ...job, id, name, index: i + 1 } });
        let sample: Sample;
        try {
          const value = await invoke<number>("measure_node", { subscription, node: name, kind, id });
          sample = { value, time: Date.now() };
        } catch (e) { sample = { error: String(e), time: Date.now() }; }
        if (get().stopping) break;
        const key = resultKey(subscription, name);
        const results = { ...get().results, [key]: { ...get().results[key], [kind]: sample } };
        set({ results });
        try { localStorage.setItem(cacheKey, JSON.stringify(results)); } catch { /* Session results remain available. */ }
      }
    } finally { unsubscribe?.(); set({ job: null, stopping: false }); }
  },
  stop: async () => {
    const job = get().job;
    if (!job) return;
    set({ stopping: true });
    await invoke("cancel_node_test", { id: job.id }).catch(() => {});
  },
}));

export function displaySample(sample: Sample | undefined, kind: MeasureKind) {
  if (sample?.value == null) return sample?.error ? "失败" : "未测";
  return kind === "download" ? `${sample.value.toFixed(1)} MB/s` : `${Math.round(sample.value)} ms`;
}
