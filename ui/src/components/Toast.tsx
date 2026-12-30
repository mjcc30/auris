import { useCallback, useRef, useState } from "react";

import { Icon } from "../Icon";

/** Says a message in the toast; `"error"` draws it and announces it as a failure (#904). */
export type Say = (message: string, kind?: "error") => void;

export type Shown = { message: string; error: boolean } | null;

export function useToast(): { toast: Shown; say: Say } {
  const [toast, setToast] = useState<Shown>(null);
  const timer = useRef<number | null>(null);
  const say = useCallback<Say>((message, kind) => {
    setToast({ message, error: kind === "error" });
    if (timer.current) window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => setToast(null), 4500);
  }, []);
  return { toast, say };
}

/** Both live regions stay in the page: one added with its text is not announced (#904). */
export function ToastRegion({ toast }: { toast: Shown }) {
  return (
    <div className="toast-region">
      <div role="status">{toast && !toast.error && <div className="toast">{toast.message}</div>}</div>
      <div role="alert">{toast?.error && <div className="toast error"><Icon name="warning" size={18} />{toast.message}</div>}</div>
    </div>
  );
}
