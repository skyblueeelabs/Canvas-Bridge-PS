import { useSyncExternalStore } from "react";
import type { LogEntry, LogLevel, ProviderBalance } from "../types";

// ============================================================================
// 1. 独立日志 Store（app:log 不再触发 5000 行 App.tsx 整树重渲染）
// ============================================================================
let logEntries: LogEntry[] = [];
const logListeners = new Set<() => void>();

function emitLogChange() {
  for (const fn of logListeners) fn();
}

export const logsStore = {
  subscribe(listener: () => void) {
    logListeners.add(listener);
    return () => {
      logListeners.delete(listener);
    };
  },
  getSnapshot(): LogEntry[] {
    return logEntries;
  },
  pushEntry(entry: LogEntry) {
    logEntries = [entry, ...logEntries].slice(0, 600);
    emitLogChange();
  },
  push(level: LogLevel, text: string, detail?: string) {
    const now = new Date();
    const entry: LogEntry = {
      id: `${now.getTime()}_${Math.random().toString(36).slice(2, 7)}`,
      time: now.toLocaleTimeString("zh-CN", { hour12: false }),
      level,
      text,
      detail: detail || undefined
    };
    logsStore.pushEntry(entry);
  },
  clear() {
    if (logEntries.length === 0) return;
    logEntries = [];
    emitLogChange();
  }
};

export function useLogs(): LogEntry[] {
  return useSyncExternalStore(logsStore.subscribe, logsStore.getSnapshot);
}

export function useLogCount(): number {
  return useSyncExternalStore(logsStore.subscribe, () => logEntries.length);
}

// ============================================================================
// 2. 零拷贝 cbimg URL 助手（消除前端缩略图→原图的 IPC 往返）
// ============================================================================
export function isProtocolImageUrl(url?: string | null): boolean {
  if (!url) return false;
  return url.startsWith("http://cbimg.localhost/") || url.startsWith("cbimg://localhost/");
}

export function protocolFullUrlFrom(url?: string | null): string | null {
  if (!isProtocolImageUrl(url)) return null;
  const q = url!.indexOf("?");
  return q >= 0 ? url!.slice(0, q) : url!;
}

export function protocolThumbUrlFrom(url?: string | null, width = 360): string | null {
  const full = protocolFullUrlFrom(url);
  if (!full) return null;
  return `${full}?w=${width}`;
}

// ============================================================================
// 3. 余额 SWR 持久化缓存（切换供应商 0ms 秒显上次余额，后台静默刷新）
// ============================================================================
const BALANCE_CACHE_KEY = "cb_balance_swr_v1";

export function loadCachedBalances(): Record<string, ProviderBalance> {
  try {
    const raw = localStorage.getItem(BALANCE_CACHE_KEY);
    if (!raw) return {};
    const parsed = JSON.parse(raw);
    if (parsed && typeof parsed === "object") {
      return parsed as Record<string, ProviderBalance>;
    }
  } catch {
    // ignore
  }
  return {};
}

export function saveCachedBalance(profileId: string, balance: ProviderBalance) {
  try {
    const current = loadCachedBalances();
    current[profileId] = balance;
    localStorage.setItem(BALANCE_CACHE_KEY, JSON.stringify(current));
  } catch {
    // ignore
  }
}

export function removeCachedBalances(profileIds: string[]) {
  if (!profileIds.length) return;
  try {
    const current = loadCachedBalances();
    let changed = false;
    for (const id of profileIds) {
      if (id in current) {
        delete current[id];
        changed = true;
      }
    }
    if (changed) {
      localStorage.setItem(BALANCE_CACHE_KEY, JSON.stringify(current));
    }
  } catch {
    // ignore
  }
}

// ============================================================================
// 4. 分模型历史平均耗时 EMA 预测器（打破 25s 黑盒等待感）
// ============================================================================
const MODEL_ETA_KEY = "cb_model_eta_ms_v1";

function loadEtaMap(): Record<string, number> {
  try {
    const raw = localStorage.getItem(MODEL_ETA_KEY);
    if (!raw) return {};
    const parsed = JSON.parse(raw);
    if (parsed && typeof parsed === "object") return parsed as Record<string, number>;
  } catch {
    // ignore
  }
  return {};
}

export function recordModelDuration(model: string, durationMs: number) {
  const key = (model || "").trim();
  if (!key || !Number.isFinite(durationMs) || durationMs < 1000 || durationMs > 300_000) return;
  try {
    const map = loadEtaMap();
    const prev = map[key];
    map[key] = prev ? Math.round(prev * 0.65 + durationMs * 0.35) : Math.round(durationMs);
    localStorage.setItem(MODEL_ETA_KEY, JSON.stringify(map));
  } catch {
    // ignore
  }
}

export function estimateModelDurationMs(model: string): number {
  const key = (model || "").trim();
  if (!key) return 22_000;
  const map = loadEtaMap();
  if (map[key] && map[key] > 1500) return map[key];
  const lower = key.toLowerCase();
  if (lower.includes("flash") || lower.includes("mini")) return 12_000;
  if (lower.includes("4k") || lower.includes("pro")) return 26_000;
  return 20_000;
}
