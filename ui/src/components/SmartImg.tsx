import { useEffect, useRef, useState } from "react";
import { Icon } from "../Icon";

/// A picture that gets its address only when it comes near the screen (#1059).
/// `loading="lazy"` is not enough: WebKit ignores it when React sets it after
/// `src`, and browsers load a picture they still have in memory at once, wherever
/// it is, so a list opened again asked every picture.
export function LazyImg({ src, alt, onError }: { src: string; alt: string; onError: () => void }) {
  const ref = useRef<HTMLImageElement>(null);
  const [near, setNear] = useState(typeof IntersectionObserver === "undefined");
  useEffect(() => {
    const img = ref.current;
    if (near || !img) return;
    // The margin only counts from the element that scrolls: the page content.
    const observer = new IntersectionObserver((entries) => { if (entries.some((e) => e.isIntersecting)) setNear(true); },
      { root: img.closest("main"), rootMargin: "600px" });
    observer.observe(img);
    return () => observer.disconnect();
  }, [near]);
  return <img ref={ref} src={near ? src : undefined} alt={alt} onError={onError} />;
}

/// Image avec repli : pochette embarquée (locale) → image externe Deezer → icône.
export function SmartImg({ local, fallback, icon, size = 44, alt = "" }: { local: string | null; fallback?: string | null; icon: string; size?: number; alt?: string }) {
  const [src, setSrc] = useState<string | null>(local ?? fallback ?? null);
  const [usedFallback, setUsedFallback] = useState(false);
  useEffect(() => { setSrc(local ?? fallback ?? null); setUsedFallback(false); }, [local, fallback]);
  if (!src) return <Icon name={icon} size={size} />;
  return (
    <LazyImg src={src} alt={alt}
      onError={() => {
        if (!usedFallback && fallback && src !== fallback) { setUsedFallback(true); setSrc(fallback); }
        else setSrc(null);
      }} />
  );
}
