import { createElement, useEffect, useState, type ComponentProps, type ComponentType } from "react";

/** `React.lazy` without `Suspense`: draws nothing until the code is there. React 19 keeps
 * whatever a `Suspense` reveals back until 300 ms after its fallback, on every first opening (#1187). */
export function lazy<T extends ComponentType<any>>(load: () => Promise<{ default: T }>): ComponentType<ComponentProps<T>> {
  let loaded: T | null = null;
  return function LazyView(props: ComponentProps<T>) {
    const [View, setView] = useState(() => loaded);
    useEffect(() => {
      if (View) return;
      load().then(
        (m) => { loaded = m.default; setView(() => m.default); },
        (e: unknown) => setView(() => { throw e; }), // a drawing error, as React.lazy does
      );
    }, [View]);
    return View && createElement(View, props);
  };
}
