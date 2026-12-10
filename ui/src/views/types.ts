// Types partagés entre les vues.

import type { FavKind, Favorites, PinKind, Pins } from "../api";

export type View = "home" | "library" | "browse" | "search" | "radios" | "queue" | "downloads" | "playlists" | "favorites" | "sources" | "multiroom" | "plugins" | "settings" | "display";
export type NpTab = "cover" | "infos" | "lyrics";
export type Facet = { kind: "genre"; name: string } | { kind: "decade"; decade: number };
export type LibProps = {
  favs: Favorites;
  onToggleFav: (kind: FavKind, id: string) => void;
  pins: Pins;
  onTogglePin: (kind: PinKind, id: string) => void;
};
