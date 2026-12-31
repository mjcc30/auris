// Icônes SVG inline 24px, stroke 2px (charte graphique, style Material Symbols).

import type { ReactNode } from "react";
export function Icon({ name, size = 24, filled = false, className = "" }: { name: string; size?: number; filled?: boolean; className?: string }) {
  const P: Record<string, ReactNode> = {
    home: (<><path d="M3 11l9-8 9 8" /><path d="M5 9.5V21h14V9.5" /></>),
    note: (<><path d="M9 18V5l12-2v13" /><circle cx="6" cy="18" r="3" /><circle cx="18" cy="16" r="3" /></>),
    // Brand mark: Celtic harp. Frame inherits currentColor (adapts to light/dark
    // theme), strings use the accent (gold) so they stay visible on both themes.
    harp: (<><path d="M5.5 3.5H7.5M6.5 3.5V20.5M4.5 20.5H13.5M6.5 4.5C10.2 2.4 13.8 7.2 19 5.2C16.5 10.6 14 15.8 11.5 20.5" />
      <line x1={8.7} y1={4.2} x2={8.7} y2={20.5} stroke="var(--accent)" strokeWidth={1.2} />
      <line x1={10.8} y1={4.8} x2={10.8} y2={20.5} stroke="var(--accent)" strokeWidth={1.2} />
      <line x1={12.9} y1={5.6} x2={12.9} y2={17.6} stroke="var(--accent)" strokeWidth={1.2} />
      <line x1={15.0} y1={6.1} x2={15.0} y2={13.2} stroke="var(--accent)" strokeWidth={1.2} />
      <line x1={17.1} y1={5.7} x2={17.1} y2={8.8} stroke="var(--accent)" strokeWidth={1.2} /></>),
    folder: <path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V7z" />,
    queue: <path d="M4 6h16M4 12h16M4 18h10" />,
    playlist: (<><path d="M3 6h12M3 10h12M3 14h7" /><circle cx="17" cy="17" r="3" /><path d="M20 17V7l-3-1" /></>),
    gear: (<><circle cx="12" cy="12" r="3.2" /><path d="M12 2.5v3M12 18.5v3M2.5 12h3M18.5 12h3M5.3 5.3l2.1 2.1M16.6 16.6l2.1 2.1M18.7 5.3l-2.1 2.1M7.4 16.6l-2.1 2.1" /></>),
    search: (<><circle cx="11" cy="11" r="7" /><path d="m20.5 20.5-4-4" /></>),
    usb: (<><path d="M9 3v4M15 3v4" /><path d="M7 7h10v4a5 5 0 0 1-10 0V7z" /><path d="M12 16v5" /><circle cx="12" cy="13.5" r="0.5" fill="currentColor" /></>),
    server: (<><rect x="3" y="4" width="18" height="7" rx="2" /><rect x="3" y="13" width="18" height="7" rx="2" /><path d="M7 7.5h.01M7 16.5h.01" strokeWidth="2.6" /></>),
    radio: (<><rect x="3" y="9" width="18" height="11" rx="2" /><path d="M7 9l11-5" /><circle cx="8" cy="14.5" r="1.8" /><path d="M13.5 12.5h4M13.5 16h4" /></>),
    record: <circle cx="12" cy="12" r="6.5" fill="currentColor" stroke="none" />,
    podcast: (<><circle cx="12" cy="9" r="2.4" fill="currentColor" stroke="none" /><path d="M7.8 13.2a6 6 0 0 1 8.4 0" /><path d="M5.2 16a9.6 9.6 0 0 1 13.6 0" /><path d="M12 11.5V21" /><path d="M8.5 21h7" /></>),
    link: (<><path d="M10 14a5 5 0 0 0 7.1 0l2.9-2.9a5 5 0 0 0-7.1-7.1L11.5 5.4" /><path d="M14 10a5 5 0 0 0-7.1 0L4 12.9a5 5 0 0 0 7.1 7.1l1.4-1.4" /></>),
    // #540 : coller un token de session (Qobuz/Tidal)
    key: (<><circle cx="8" cy="15.5" r="4.2" /><path d="m11.2 12.3 8.3-8.3M16.5 7l2.6 2.6M13.9 9.6l2.6 2.6" /></>),
    share: (<><circle cx="6" cy="12" r="2.6" /><circle cx="17.5" cy="5.5" r="2.6" /><circle cx="17.5" cy="18.5" r="2.6" /><path d="m8.4 10.7 6.8-4M8.4 13.3l6.8 4" /></>),
    // iOS share button, as the install steps name it (#898).
    "share-ios": (<><path d="M12 3v12M8 7l4-4 4 4" /><path d="M8 10H7a2 2 0 0 0-2 2v7a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2v-7a2 2 0 0 0-2-2h-1" /></>),
    play: <path d="M8 5.5v13l11-6.5z" fill="currentColor" stroke="none" />,
    pause: <path d="M7 5h3.5v14H7zM13.5 5H17v14h-3.5z" fill="currentColor" stroke="none" />,
    next: (<><path d="M6 5.5v13l8.5-6.5z" fill="currentColor" stroke="none" /><rect x="15.5" y="5" width="2.6" height="14" rx="1" fill="currentColor" stroke="none" /></>),
    prev: (<><path d="M18 5.5v13L9.5 12z" fill="currentColor" stroke="none" /><rect x="5.9" y="5" width="2.6" height="14" rx="1" fill="currentColor" stroke="none" /></>),
    stop: <rect x="6" y="6" width="12" height="12" rx="1.5" fill="currentColor" stroke="none" />,
    shuffle: (<><path d="M16 4h4v4" /><path d="M4 20 20 4" /><path d="M20 16v4h-4" /><path d="m14.5 14.5 5.5 5.5" /><path d="M4 4l5.5 5.5" /></>),
    repeat: (<><path d="m17 2.5 4 4-4 4" /><path d="M3 11.5v-1a4 4 0 0 1 4-4h14" /><path d="m7 21.5-4-4 4-4" /><path d="M21 12.5v1a4 4 0 0 1-4 4H3" /></>),
    repeatOne: (<><path d="m17 2.5 4 4-4 4" /><path d="M3 11.5v-1a4 4 0 0 1 4-4h14" /><path d="m7 21.5-4-4 4-4" /><path d="M21 12.5v1a4 4 0 0 1-4 4H3" /><path d="M11 10.5h1.2v4.5" /></>),
    heart: <path d="M12 20.5C7 16.5 3.5 13.3 3.5 9.6 3.5 7 5.5 5 8 5c1.6 0 3.1.8 4 2.1C12.9 5.8 14.4 5 16 5c2.5 0 4.5 2 4.5 4.6 0 3.7-3.5 6.9-8.5 10.9z" />,
    pin: <path d="M16 9V4h1c.55 0 1-.45 1-1s-.45-1-1-1H7c-.55 0-1 .45-1 1s.45 1 1 1h1v5c0 1.66-1.34 3-3 3v2h5.97v7l1 1 1-1v-7H19v-2c-1.66 0-3-1.34-3-3z" fill="currentColor" stroke="none" />,
    dots: (<><circle cx="5" cy="12" r="1.6" fill="currentColor" stroke="none" /><circle cx="12" cy="12" r="1.6" fill="currentColor" stroke="none" /><circle cx="19" cy="12" r="1.6" fill="currentColor" stroke="none" /></>),
    download: (<><path d="M12 3v11" /><path d="m7 10 5 5 5-5" /><path d="M4 20h16" /></>),
    disc: (<><circle cx="12" cy="12" r="9" /><circle cx="12" cy="12" r="2.6" /></>),
    // #832 : « Choisir une autre vidéo » (copies candidates d'un titre Spotify)
    // #870 : corps agrandi (5..19 au lieu de 6..18) pour remplir la boîte 24 px
    // comme les icônes voisines — avant, l'icône flottait avec trop de marge.
    video: (<><rect x="2.5" y="5" width="13.5" height="14" rx="2" /><path d="m16 10 5.5-3.5v11l-5.5-3.5" /></>),
    // #870 : marque YouTube (bouton lecture dans un rectangle arrondi) — ouvre
    // la vidéo de la copie dans un onglet (menu de matching, panneau Infos).
    youtube: (<><rect x="2.5" y="5.5" width="19" height="13" rx="3.5" /><path d="M10.2 9.3v5.4l4.8-2.7z" fill="currentColor" stroke="none" /></>),
    copy: (<><rect x="9" y="9" width="12" height="12" rx="2" /><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1" /></>),
    trash: (<><path d="M4 7h16" /><path d="M9 7V4h6v3" /><path d="M6 7l1 13a2 2 0 0 0 2 2h6a2 2 0 0 0 2-2l1-13" /></>),
    edit: <path d="M17 3.5a2.6 2.6 0 1 1 3.7 3.7L7.5 20.4 2.5 21.5l1.1-5z" />,
    close: <path d="M6 6l12 12M18 6 6 18" />,
    // the mark of an error toast (#904)
    warning: (<><path d="M12 4 2.5 20h19z" /><path d="M12 10v4M12 17h.01" /></>),
    up: (<><path d="M12 19V5" /><path d="m5 12 7-7 7 7" /></>),
    down: (<><path d="M12 5v14" /><path d="m19 12-7 7-7-7" /></>),
    // drag handle (6 points), queue reorder #432
    grip: (<><circle cx="9" cy="6" r="1.5" fill="currentColor" stroke="none" /><circle cx="15" cy="6" r="1.5" fill="currentColor" stroke="none" /><circle cx="9" cy="12" r="1.5" fill="currentColor" stroke="none" /><circle cx="15" cy="12" r="1.5" fill="currentColor" stroke="none" /><circle cx="9" cy="18" r="1.5" fill="currentColor" stroke="none" /><circle cx="15" cy="18" r="1.5" fill="currentColor" stroke="none" /></>),
    plus: <path d="M12 5v14M5 12h14" />,
    minus: <path d="M5 12h14" />,
    grid: (<><rect x="4" y="4" width="7" height="7" rx="1.5" /><rect x="13" y="4" width="7" height="7" rx="1.5" /><rect x="4" y="13" width="7" height="7" rx="1.5" /><rect x="13" y="13" width="7" height="7" rx="1.5" /></>),
    list: <path d="M4 6h16M4 12h16M4 18h16" />,
    menu: <path d="M4 7h16M4 12h16M4 17h16" />,
    back: (<><path d="M19 12H5" /><path d="m11 18-6-6 6-6" /></>),
    chevron: <path d="m6 9 6 6 6-6" />,
    eject: (<><path d="M12 15V4" /><path d="m7 9 5-5 5 5" /><path d="M4 19h16" /></>),
    refresh: (<><path d="M20 12a8 8 0 1 1-2.34-5.66" /><path d="M20 4v5h-5" /></>),
    // #463 : scan d'une source (coins de viseur + ligne de balayage)
    scan: (<><path d="M3 7V5a2 2 0 0 1 2-2h2" /><path d="M17 3h2a2 2 0 0 1 2 2v2" /><path d="M21 17v2a2 2 0 0 1-2 2h-2" /><path d="M7 21H5a2 2 0 0 1-2-2v-2" /><path d="M3 12h18" /></>),
    speaker: (<><rect x="6" y="3" width="12" height="18" rx="2" /><circle cx="12" cy="14.5" r="3.2" /><circle cx="12" cy="7.5" r="1.2" /></>),
    bluetooth: (<path d="M7 7l10 10-5 4V3l5 4L7 17" />),
    cast: (<><path d="M2 8.5V6a2 2 0 0 1 2-2h16a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2h-6" /><path d="M2 12a8 8 0 0 1 8 8" /><path d="M2 16a4 4 0 0 1 4 4" /><circle cx="2.5" cy="19.5" r="1" fill="currentColor" stroke="none" /></>),
    display: (<><rect x="2.5" y="4" width="19" height="13" rx="2" /><path d="M9 21h6M12 17v4" /></>),
    group: (<><circle cx="8" cy="9" r="3" /><path d="M2.5 19a5.5 5.5 0 0 1 11 0" /><circle cx="17" cy="10" r="2.4" /><path d="M15.5 19a4.6 4.6 0 0 1 6-4.4" /></>),
    devices: (<><rect x="2" y="5" width="13" height="10" rx="1.5" /><path d="M6 19h6" /><rect x="17" y="9" width="5" height="10" rx="1.2" /></>),
    moon: <path d="M20 13.5A8 8 0 1 1 10.5 4 6.5 6.5 0 0 0 20 13.5z" />,
    alarm: (<><circle cx="12" cy="13" r="7.5" /><path d="M12 9.5V13l2.5 2" /><path d="m5 3.5-2.5 2M19 3.5l2.5 2" /></>),
    power: (<><path d="M12 3v8" /><path d="M6.6 6.6a7.5 7.5 0 1 0 10.8 0" /></>),
    sliders: (<><path d="M4 8h10M18 8h2M4 16h4M12 16h8" /><circle cx="16" cy="8" r="2" /><circle cx="10" cy="16" r="2" /></>),
    globe: (<><circle cx="12" cy="12" r="9" /><path d="M3 12h18" /><path d="M12 3a13.5 13.5 0 0 1 0 18M12 3a13.5 13.5 0 0 0 0 18" /></>),
    star: (<><path d="m12 3 2.7 5.8 6.3.7-4.7 4.3 1.3 6.2-5.6-3.2-5.6 3.2 1.3-6.2L3 9.5l6.3-.7z" /></>),
    flame: <path d="M12 21c-3.9 0-7-2.9-7-6.8 0-2.7 1.5-4.6 2.8-6.2C9 6.5 10 5 10 3c3 1.5 4.5 4 4.3 6.5 1-.4 1.7-1.2 2-2.5C18.5 8.5 19 10.8 19 14.2 19 18.1 15.9 21 12 21z" />,
    trophy: (<><path d="M7 4h10v4a5 5 0 0 1-10 0V4z" /><path d="M7 5H4a3 3 0 0 0 3 4M17 5h3a3 3 0 0 1-3 4" /><path d="M12 13v4" /><path d="M8 21h8M10 17h4v4h-4z" /></>),
    marker: (<><path d="M12 21c-4-4.5-7-8-7-11a7 7 0 0 1 14 0c0 3-3 6.5-7 11z" /><circle cx="12" cy="10" r="2.5" /></>),
    puzzle: (<><path d="M10 3.5a2 2 0 0 1 4 0V5h4a1.5 1.5 0 0 1 1.5 1.5V10h-1.5a2 2 0 0 0 0 4h1.5v4.5A1.5 1.5 0 0 1 18 20h-4v-1.5a2 2 0 0 0-4 0V20H6a1.5 1.5 0 0 1-1.5-1.5V14H6a2 2 0 0 0 0-4H4.5V6.5A1.5 1.5 0 0 1 6 5h4V3.5z" /></>),
    sparkles: (<><path d="M12 3l1.9 5.1L19 10l-5.1 1.9L12 17l-1.9-5.1L5 10l5.1-1.9z" /><path d="M18.5 14.5l.8 2.2 2.2.8-2.2.8-.8 2.2-.8-2.2-2.2-.8 2.2-.8z" /></>),
    user: (<><circle cx="12" cy="8" r="4" /><path d="M4 20c1.5-3.5 4.5-5 8-5s6.5 1.5 8 5" /></>),
    bug: (<><rect x="8" y="9" width="8" height="11" rx="4" /><path d="M12 9V5.5M9.3 6.2 10.8 9M14.7 6.2 13.2 9" /><path d="M8 12H3.5M8 16l-3.8 2.2M16 12h4.5M16 16l3.8 2.2M8.2 9.5 4.8 7.5M15.8 9.5l3.4-2" /></>),
    palette: (<><path d="M12 3a9 9 0 1 0 0 18c1.2 0 2-.9 2-2 0-.6-.2-1-.6-1.4-.3-.4-.5-.8-.5-1.3 0-1 .8-1.8 1.8-1.8H17a4.5 4.5 0 0 0 4.5-4.5C21.5 6 17.2 3 12 3z" /><circle cx="7.5" cy="11" r="1.1" fill="currentColor" stroke="none" /><circle cx="10.5" cy="7.5" r="1.1" fill="currentColor" stroke="none" /><circle cx="15" cy="7.8" r="1.1" fill="currentColor" stroke="none" /></>),
    wifi: (<><path d="M2.5 9.5a14 14 0 0 1 19 0" /><path d="M5.5 13a9.5 9.5 0 0 1 13 0" /><path d="M8.6 16.4a5 5 0 0 1 6.8 0" /><circle cx="12" cy="19.5" r="1.2" fill="currentColor" stroke="none" /></>),
    chip: (<><rect x="6" y="6" width="12" height="12" rx="2" /><rect x="10" y="10" width="4" height="4" /><path d="M9 2.5v3M15 2.5v3M9 18.5v3M15 18.5v3M2.5 9h3M2.5 15h3M18.5 9h3M18.5 15h3" /></>),
    wave: (<><path d="M3 12h2M7 8v8M11 4v16M15 7v10M19 10v4M21 12h0" /></>),
    spotify: (<><circle cx="12" cy="12" r="9" /><path d="M7.5 9.8c3-.9 6.3-.6 9 .9M8 12.7c2.5-.7 5-.4 7.2.8M8.6 15.4c1.9-.5 3.8-.3 5.5.6" /></>),
    archive: (<><path d="M3 8 12 3.5 21 8z" /><path d="M6 10v8M12 10v8M18 10v8" /><path d="M3 20h18" /></>),
    deezer: (<><path d="M4 17v2M9 13v6M14 9v10M19 5v14" strokeWidth="2.4" /></>),
    qobuz: (<><circle cx="11.5" cy="11.5" r="7.5" /><circle cx="11.5" cy="11.5" r="2.2" /><path d="m14.8 14.8 5.2 5.2" /></>),
    tidal: (<><path d="M6 5.5 9 8.5 6 11.5 3 8.5zM12 5.5 15 8.5 12 11.5 9 8.5zM18 5.5 21 8.5 18 11.5 15 8.5zM12 11.5 15 14.5 12 17.5 9 14.5z" fill="currentColor" stroke="none" /></>),
    accessibility: (<><circle cx="12" cy="4.8" r="2" fill="currentColor" stroke="none" /><path d="M4.5 9h15M12 9v5.5M12 14.5 8 21M12 14.5 16 21" /></>),
  };
  return (
    <svg
      width={size} height={size} viewBox="0 0 24 24" fill="none"
      stroke="currentColor" strokeWidth={2} strokeLinecap="round" strokeLinejoin="round"
      className={`ico-svg ${className}`} aria-hidden="true"
      style={filled ? { fill: "currentColor" } : undefined}
    >
      {P[name] ?? P.note}
    </svg>
  );
}
