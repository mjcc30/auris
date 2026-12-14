# Loading Times, Request Telemetry & Perceived Speed

Audit and 3-stage plan to measure every request in Auris, reduce real backend
latency without degrading service, and replace bare `"Chargement…"` placeholders
with smooth perceived-speed patterns.

Tracked in GitHub backlog:

- **#584** — Lot 1: Request timing & observability (`Server-Timing`, `/api/system/metrics`, client telemetry)
- **#585** — Lot 2: Backend latency improvements (`search_sources` parallelism, `?source=` short-circuit, browse dedup, HTTP cache/compression)
- **#586** — Lot 3: Frontend perceived speed (CSS skeleton loaders, 150 ms anti-flash delay, `AbortController`, SWR, optimistic UI)

---

## 1. Current State & Identified Bottlenecks

### Observability gaps
- **Backend (`crates/auris-web/src/lib.rs`)**: `router()` has no timing middleware (`Server-Timing` header, slow-request warning logs, or per-route latency aggregates).
- **Frontend (`ui/src/api.ts`)**: `req()` does not record `performance.now()` durations or cache-hit vs network ratios.

### Backend latency hotspots
1. **Sequential multi-source search (`crates/auris-sources/src/manager.rs`)**:
   `SourcesManager::search_sources` iterates `for s in self.list()` and awaits `b.search(query).await` sequentially. Active remote backends (`Qobuz`, `Tidal`, `YouTube/yt-dlp`, `Deezer`, `Archive`) add up their latencies linearly.
2. **Late `?source=` filtering (`crates/auris-web/src/lib.rs`)**:
   `get_search` queries all enabled sources via `search_sources(&query).await` before filtering with `sources_group_filtered(..., source)`.
3. **Un-cached / un-deduplicated browse paths**:
   - `api.browse(uri)` in `ui/src/api.ts` bypasses the client `cached(...)` helper (unlike `albums`, `artists`, `sources`, `radios`), so back-navigation re-fetches remote directories.
   - Concurrent `SourcesManager::browse` calls for the same remote URI do not coalesce in-flight requests (*singleflight*).
   - `browse_upnp` executes synchronously on the async path without dedicated offloading/short caching.
4. **Large payloads & artwork caching**:
   Large library JSON payloads (`/api/library/tracks`, `albums`, `artists`) and artwork routes (`/api/library/cover/{id}`, `/api/browse/cover`) lack HTTP compression (`CompressionLayer`) and tuned `Cache-Control` headers.

### Frontend UX gaps
- Views (`TrackTable.tsx`, `Browse.tsx`, `Search.tsx`, `Radios.tsx`, `Home.tsx`, `Library.tsx`, `FsPicker.tsx`) render a plain `<div className="empty">{t("Chargement…")}</div>` placeholder:
  - Layout jump (CLS) when rows/cards arrive.
  - Visual flicker on fast local responses (`< 150 ms`).
  - No `AbortController` to cancel stale searches or folder navigations on rapid input.
  - No Stale-While-Revalidate (SWR) reuse on `browse`, `artist`, or `listenStats`.

---

## 2. Three-Stage Execution Plan

### Lot 1 — Measure Every Request (#584)
Pure observability with zero functional changes:

1. **Axum timing middleware (`crates/auris-web`)**:
   - Measure elapsed time (`Instant::now()`) on `/api/*`.
   - Emit `Server-Timing: app;dur=<ms>` on responses for DevTools inspection.
   - Log slow requests via `tracing::warn!` above a configurable threshold (e.g. `> 500 ms`).
   - Aggregate bounded per-route stats using `MatchedPath` (`count`, `errors`, `avg_ms`, `p95_ms`, `max_ms`) and expose `GET /api/system/metrics` (covered in `ui/e2e/mock-server.mjs`).
2. **Client telemetry (`ui/src/api.ts`)**:
   - Record `performance.now()` in `req()` and track cache hits (`cached()`) vs network round-trips (`window.__aurisPerf`).

### Lot 2 — Backend Latency Gains (#585)
Driven by Lot 1 measurements, with strict non-regression guarantees:

1. **Parallel `search_sources` with per-source timeout**:
   Use `futures_util::future::join_all` (or `JoinSet`) with a per-backend timeout (e.g. `6 s`) so a slow or unreachable remote source never stalls local results or other backends.
2. **`?source=` short-circuit & parallel `get_search`**:
   Query only the requested backend when `source=` is specified, and run local library/radio search alongside `search_sources` via `tokio::join!`.
3. **In-flight `browse` deduplication & UPnP offload**:
   Coalesce concurrent identical remote `browse` calls and offload/cache `browse_upnp`.
4. **Compression & cover headers**:
   Enable gzip compression for large JSON responses and `Cache-Control` headers on immutable/content-addressed cover endpoints.

### Lot 3 — Frontend Perceived Speed (#586)
Respecting the first-screen bundle budget (`< 250 kB` gzip, `#177`) and `UX/UI/DX` ratchet (`#479`):

1. **Pure CSS skeleton loaders**:
   Lightweight `<SkeletonCards />` and `<SkeletonRows />` components built on existing theme tokens (`--bg`, `--surface`) with `prefers-reduced-motion` support and matching final layout geometry (preventing CLS).
2. **150 ms anti-flash threshold & long-wait feedback**:
   Wait `150 ms` (`useDelayedLoading`) before displaying a skeleton or topbar progress bar so local queries feel instant; after `2–3 s`, surface context (*"Querying remote sources…"*) and a cancel action.
3. **`AbortController` & SWR**:
   Pass `AbortSignal` into `req()` from `Search` and `Browse` to cancel superseded requests, extend `cached()` with SWR on `browse`/`artist`/`listenStats`, and apply optimistic UI updates with rollback on favorites and queue actions.

---

## 3. Non-Regression Invariants

- **No silent errors**: slow-source timeouts must degrade gracefully per source (log + clear partial indicator if needed) without breaking local playback or library access.
- **Bundle & UX/UI/DX ratchets**: zero third-party skeleton/animation libraries; verified against `tools/bundle-budget.py`, `tools/uxdx_score.py`, `tools/i18n-audit.py`, and Playwright before/after screenshots.
- **Testing**: deterministic unit tests (parallel timing bounds in `auris-sources`, middleware metrics in `auris-web`, Vitest coverage for `useDelayedLoading`, `AbortController`, and SWR).
