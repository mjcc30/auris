import { useEffect, useState } from "react";
import { Icon } from "../Icon";

/// Image avec repli : pochette embarquée (locale) → image externe Deezer → icône.
export function SmartImg({ local, fallback, icon, size = 44, alt = "" }: { local: string | null; fallback?: string | null; icon: string; size?: number; alt?: string }) {
  const [src, setSrc] = useState<string | null>(local ?? fallback ?? null);
  const [usedFallback, setUsedFallback] = useState(false);
  useEffect(() => { setSrc(local ?? fallback ?? null); setUsedFallback(false); }, [local, fallback]);
  if (!src) return <Icon name={icon} size={size} />;
  return (
    <img src={src} alt={alt} loading="lazy"
      onError={() => {
        if (!usedFallback && fallback && src !== fallback) { setUsedFallback(true); setSrc(fallback); }
        else setSrc(null);
      }} />
  );
}
