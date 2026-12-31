import { type Dispatch, type SetStateAction, useCallback, useRef, useState } from "react";

import { Icon } from "../Icon";

/** Says a message in the toast; `"error"` draws it and announces it as a failure (#904). */
export type Say = (message: string, kind?: "error") => void;

export type Shown = { message: string | null; error: string | null };

/** One toast slot: the newest text wins, and leaves 4.5 s later. */
function useSlot(): [string | null, Dispatch<SetStateAction<string | null>>] {
  const [text, setText] = useState<string | null>(null);
  const timer = useRef<number | null>(null);
  const show = useCallback((next: SetStateAction<string | null>) => {
    setText(next);
    if (timer.current) window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => setText(null), 4500);
  }, []);
  return [text, show];
}

/** A message never clears an error: the engine sends one right after the other (#904). */
export function useToast(): { toast: Shown; say: Say } {
  const [message, showMessage] = useSlot();
  const [error, showError] = useSlot();
  const say = useCallback<Say>((text, kind) => (kind === "error" ? showError : showMessage)(text), [showMessage, showError]);
  return { toast: { message, error }, say };
}

/** Both live regions stay in the page: one added with its text is not announced (#904). */
export function ToastRegion({ toast: { message, error } }: { toast: Shown }) {
  return (
    <div className="toast-region">
      <div role="status">{message !== null && <div className="toast">{message}</div>}</div>
      <div role="alert">{error !== null && <div className="toast error"><Icon name="warning" size={18} />{error}</div>}</div>
    </div>
  );
}
