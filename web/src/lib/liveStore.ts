import { useEffect, useState } from 'preact/hooks';
import type { VehicleSummary } from './api';

type Listener = () => void;

let summariesState: Record<string, VehicleSummary> = {};
const listeners = new Set<Listener>();
let notifyTimer: number | null = null;

function flushNotify() {
  notifyTimer = null;
  listeners.forEach((fn) => fn());
}

export function initLiveSummaries(initial: Record<string, VehicleSummary>) {
  summariesState = { ...summariesState, ...initial };
  if (notifyTimer != null && typeof window !== 'undefined') {
    window.clearTimeout(notifyTimer);
    notifyTimer = null;
  }
  flushNotify();
}

export function patchLiveSummary(carId: string, summary: VehicleSummary) {
  summariesState = { ...summariesState, [carId]: summary };
  if (typeof window === 'undefined') {
    flushNotify();
    return;
  }
  if (notifyTimer == null) {
    notifyTimer = window.setTimeout(flushNotify, 500);
  }
}

export function getLiveSummariesSnapshot(): Record<string, VehicleSummary> {
  return summariesState;
}

export function useLiveSummaries(): Record<string, VehicleSummary> {
  const [snap, setSnap] = useState<Record<string, VehicleSummary>>(() => summariesState);
  useEffect(() => {
    const sync = () => setSnap(summariesState);
    sync();
    listeners.add(sync);
    return () => {
      listeners.delete(sync);
    };
  }, []);
  return snap;
}

export function useLiveCarSummary(carId: number | string | null | undefined): VehicleSummary | undefined {
  const key = carId != null ? String(carId) : '';
  const [summary, setSummary] = useState<VehicleSummary | undefined>(() =>
    key ? summariesState[key] : undefined
  );
  useEffect(() => {
    if (!key) {
      setSummary(undefined);
      return;
    }
    const sync = () => {
      const next = summariesState[key];
      setSummary((prev) => (prev === next ? prev : next));
    };
    sync();
    listeners.add(sync);
    return () => {
      listeners.delete(sync);
    };
  }, [key]);
  return summary;
}
