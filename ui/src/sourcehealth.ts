// Helpers purs pour la pastille de santé des sources (#117).
import type { SourceHealth } from "./api";

export type HealthStatus = "ok" | "slow" | "down" | "unknown";

/** Seuil de latence au-delà duquel une source est « lente » (miroir du core). */
export const SLOW_LATENCY_MS = 2000;

export function statusOf(h: SourceHealth | undefined | null): HealthStatus {
  if (!h) return "unknown";
  if (!h.ok) return "down";
  if ((h.latency_ms ?? 0) > SLOW_LATENCY_MS) return "slow";
  return "ok";
}

/** Libellé court de la pastille. */
export function labelOf(h: SourceHealth | undefined | null): string {
  if (!h) return "non testée";
  if (!h.ok) return "HS";
  if (h.latency_ms == null) return "OK";
  return `OK ${h.latency_ms} ms`;
}
