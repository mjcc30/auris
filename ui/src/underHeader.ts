/** Ref of a bar that sticks right under the page header (`.lib-bar`, #1198), before its list.
 *
 * The header has no fixed height (search field, screen width, text size), and CSS cannot read it
 * from another element: `--header-h` gives it to the bar, each time it changes. */
export function underHeader(bar: HTMLElement | null): (() => void) | undefined {
  const page = bar?.parentElement;
  const header = bar?.closest(".content")?.querySelector<HTMLElement>(".topbar");
  if (!bar || !page || !header) return;
  const measure = () => bar.style.setProperty("--header-h", `${header.offsetHeight}px`);
  // Browsers leave a button reached with the keyboard where it is, even covered: it goes below the
  // bar. Not with a scroll-padding, which moves the list when a button of the bar takes the focus,
  // nor a variable on the list: each change of the header would style thousands of rows again.
  const uncover = ({ target }: FocusEvent) => {
    if (!(target instanceof HTMLElement) || bar.contains(target) || !target.matches(":focus-visible")) return;
    target.style.scrollMarginTop = `${parseFloat(getComputedStyle(bar).top) + bar.offsetHeight}px`;
    target.scrollIntoView({ block: "nearest" });
    target.style.scrollMarginTop = "";
  };
  measure();
  const size = new ResizeObserver(measure);
  size.observe(header, { box: "border-box" });
  page.addEventListener("focusin", uncover);
  return () => {
    size.disconnect();
    page.removeEventListener("focusin", uncover);
  };
}
