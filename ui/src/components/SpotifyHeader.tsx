import { spotifyHeaderLine, spotifyKind, type SpotifyEntity } from "../spotifyLink";
import { SmartImg } from "./SmartImg";

/// Header of a resolved Spotify link (#852), Spotify album view style: the
/// cover, the type, the name, then artist · year · tracks · length. Same
/// layout as the artist page (`.artist-head`).
export function SpotifyHeader({ res }: { res: SpotifyEntity }) {
  return (
    <div className="artist-head">
      <div className="cover big">
        <SmartImg local={res.cover_url ?? null} icon={res.kind === "artist" ? "user" : "note"} size={44} alt={res.name} />
      </div>
      <div>
        <div className="s" style={{ textTransform: "uppercase", letterSpacing: 1 }}>{spotifyKind(res.kind)}</div>
        <h1 style={{ margin: "4px 0" }}>{res.name}</h1>
        <div className="s">{spotifyHeaderLine(res)}</div>
      </div>
    </div>
  );
}
