// Cover Flow horizontal façon iPod Classic (#118) : molette, glisser, flèches,
// clic sur une pochette latérale pour la centrer, Entrée/clic centre pour ouvrir.
import { useEffect, useRef, useState } from "react";
import { Icon } from "../Icon";
import { flowStyle } from "../coverflow";
import { t } from "../i18n";

export interface CoverFlowItem {
  id: string;
  title: string;
  sub: string;
  img: string | null;
}

export function CoverFlow({ items, onOpen }: { items: CoverFlowItem[]; onOpen: (item: CoverFlowItem) => void }) {
  const [cur, setCur] = useState(0);
  const ref = useRef<HTMLDivElement>(null);
  const dragX = useRef<number | null>(null);

  const clamp = (i: number) => Math.max(0, Math.min(items.length - 1, i));

  // Molette non passive (React rend onWheel passif) : défile le carrousel sans scroller la page.
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const onWheel = (e: WheelEvent) => {
      e.preventDefault();
      setCur((c) => clamp(c + (e.deltaY > 0 || e.deltaX > 0 ? 1 : -1)));
    };
    el.addEventListener("wheel", onWheel, { passive: false });
    return () => el.removeEventListener("wheel", onWheel);
  }, [items.length]);

  if (items.length === 0) return null;

  return (
    <div
      ref={ref}
      className="coverflow"
      role="group"
      aria-label={t("Cover Flow")}
      tabIndex={0}
      onPointerDown={(e) => { dragX.current = e.clientX; }}
      onPointerUp={(e) => {
        if (dragX.current == null) return;
        const dx = e.clientX - dragX.current;
        dragX.current = null;
        if (Math.abs(dx) > 40) setCur((c) => clamp(c + (dx < 0 ? 1 : -1)));
      }}
      onKeyDown={(e) => {
        if (e.key === "ArrowRight") setCur((c) => clamp(c + 1));
        else if (e.key === "ArrowLeft") setCur((c) => clamp(c - 1));
        else if (e.key === "Enter" && items[cur]) onOpen(items[cur]);
      }}
    >
      <div className="cf-track">
        {items.map((it, i) => {
          const st = flowStyle(i, cur);
          const center = i === cur;
          return (
            <button
              key={it.id}
              className={`cf-item${center ? " center" : ""}`}
              style={{ transform: st.transform, opacity: st.opacity, zIndex: st.zIndex }}
              onClick={() => (center ? onOpen(it) : setCur(i))}
              aria-label={it.title}
              aria-current={center ? "true" : undefined}
            >
              {it.img ? <img src={it.img} alt="" draggable={false} /> : <Icon name="note" size={48} />}
              <span className="cf-title">{it.title}</span>
            </button>
          );
        })}
      </div>
      <div className="cf-sub">{items[cur]?.sub ?? ""}</div>
    </div>
  );
}
