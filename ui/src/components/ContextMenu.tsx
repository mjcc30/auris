import { useLayoutEffect, useRef, useState, type ReactNode } from "react";

const MARGIN = 8;

/// Menu contextuel ancré au point de clic, recadré dans le viewport (#189) :
/// flip au-dessus/à gauche s'il déborde, jamais coupé sur mobile (Pixel 9…).
export function ContextMenu({ x, y, title, onClose, children }: {
  x: number; y: number; title: string; onClose: () => void; children: ReactNode;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState({ left: x, top: y });

  // Re-mesure à chaque rendu (sous-menu « playlists ») et à chaque changement de
  // taille du menu (police chargée après le 1er paint) pour re-clamper la position.
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const clamp = () => {
      const r = el.getBoundingClientRect();
      // clientWidth/Height = viewport layout (fiable en émulation mobile, où
      // window.innerWidth peut dépasser à cause d'un débordement de page).
      const vw = document.documentElement.clientWidth;
      const vh = document.documentElement.clientHeight;
      let left = Math.min(x, vw - r.width - MARGIN);
      let top = Math.min(y, vh - r.height - MARGIN);
      left = Math.max(MARGIN, left);
      top = Math.max(MARGIN, top);
      setPos((p) => (p.left === left && p.top === top ? p : { left, top }));
    };
    clamp();
    const ro = new ResizeObserver(clamp);
    ro.observe(el);
    window.addEventListener("resize", clamp);
    return () => { ro.disconnect(); window.removeEventListener("resize", clamp); };
  });

  return (
    <>
      <div className="menu-overlay" onClick={onClose} onContextMenu={(e) => { e.preventDefault(); onClose(); }} />
      <div ref={ref} className="ctx-menu" style={{ left: pos.left, top: pos.top }}>
        <div className="ctx-title">{title}</div>
        {children}
      </div>
    </>
  );
}
