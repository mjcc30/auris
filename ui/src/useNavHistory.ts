// Navigation state kept in the browser URL and history.

import { useEffect, useRef, useState } from "react";

import { resumeSearch } from "./searchResume";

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

/// #671: an item opened from the search results gets a history entry, so the
/// Back button of Browse, the browser Back and the mobile back gesture all
/// return to the search, restored as it was.
export function useSearchReturn(view: View, setView: (v: View) => void) {
  const [fromSearch, setFromSearch] = useState(false);
  useEffect(() => {
    if (view !== "browse") setFromSearch(false);
  }, [view]);
  useEffect(() => {
    if (!fromSearch) return;
    const onPop = () => {
      resumeSearch();
      setView("search");
    };
    window.addEventListener("popstate", onPop);
    return () => window.removeEventListener("popstate", onPop);
  }, [fromSearch, setView]);
  return {
    fromSearch,
    opened: () => {
      history.pushState(null, "");
      setFromSearch(true);
    },
    back: () => history.back(),
  };
}
