// #844 — order in which a remote track (Spotify link) is looked up on the sources.
import { Icon } from "../Icon";
import { t } from "../i18n";

const LABELS: Record<string, string> = { qobuz: "Qobuz", tidal: "Tidal", archive: "archive.org", youtube: "YouTube" };

/** `order` with the entry at `from` moved by `delta` places (unchanged out of bounds). */
export function moveInOrder(order: string[], from: number, delta: number): string[] {
  const to = from + delta;
  if (from < 0 || from >= order.length || to < 0 || to >= order.length) return order;
  const next = [...order];
  [next[from], next[to]] = [next[to], next[from]];
  return next;
}

export function StreamOrderList({ order, onChange }: { order: string[]; onChange: (o: string[]) => void }) {
  return (
    <ol className="stream-order" aria-label={t("Ordre de recherche des flux")}>
      {order.map((id, i) => (
        <li key={id} className="stream-order-item">
          <span className="stream-order-rank">{i + 1}</span>
          <span className="stream-order-name">{LABELS[id] ?? id}</span>
          <button className="icon-btn" disabled={i === 0} aria-label={`${t("Monter")} ${LABELS[id] ?? id}`} title={t("Monter")}
            onClick={() => onChange(moveInOrder(order, i, -1))}>
            <span style={{ display: "inline-flex", transform: "rotate(180deg)" }}><Icon name="chevron" size={16} /></span>
          </button>
          <button className="icon-btn" disabled={i === order.length - 1} aria-label={`${t("Descendre")} ${LABELS[id] ?? id}`} title={t("Descendre")}
            onClick={() => onChange(moveInOrder(order, i, 1))}>
            <Icon name="chevron" size={16} />
          </button>
        </li>
      ))}
    </ol>
  );
}
