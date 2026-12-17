// Navigation state kept in the browser URL and history.

import { useEffect, useRef } from "react";

import { type View } from "./views/types";

/// Far-view display mode (#42): `#display` in the URL opens it, leaving it clears the hash.
export function useDisplayHash(view: View, setView: (v: View) => void) {
  const hashInit = useRef(false);
  useEffect(() => {
    const h = location.hash.replace(/^#\/?/, "");
    if (!hashInit.current) {
      hashInit.current = true;
      if (h === "display") setView("display");
      return;
    }
    if (view === "display" && h !== "display") history.replaceState(null, "", "#display");
    else if (view !== "display" && h === "display") history.replaceState(null, "", location.pathname + location.search);
  }, [view, setView]);
}
