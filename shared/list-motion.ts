// Animates rows as they join or leave a list, for every element marked `data-motion-list`.
//
// One observer watches the whole page, so lists need no wiring beyond the attribute, and rows
// keep their own markup. When a row is added:
//   at the end      it slides down out from behind the row above it,
//   at the start    the rows below slide down and it appears from behind them,
//   in the middle   its neighbours part from the seam between them and it opens out from there.
// Everything after the row, including content below the list, moves with it. Removal plays the
// same motion backwards on the row that just left, which is put back until it finishes.
//
// Block rows animate their margins, so the page reflows as they grow. Table rows can't take
// margins, so the rows after them slide by transform and the table's box grows with them.

const DURATION = 260;
const EASING = "cubic-bezier(0.2, 0, 0, 1)";
/** More changes than this at once is a new list, such as a search result, not an edit. */
const MAX_CHANGES = 6;

const ghosts = new WeakSet<Node>();

type Removed = { node: HTMLElement; next: Node | null; prev: Node | null };

function siblings(el: HTMLElement) {
  return { prev: el.previousElementSibling as HTMLElement | null, next: el.nextElementSibling as HTMLElement | null };
}

/** How much of the row starts hidden above (a) and below (b) its final place. a + b is its height. */
function split(el: HTMLElement, h: number): [number, number] {
  const { prev, next } = siblings(el);
  if (prev && next) return [h / 2, h / 2];
  if (!prev && next) return [0, h];
  return [h, 0];
}

function animate(list: HTMLElement, el: HTMLElement, leaving: boolean, done?: () => void) {
  const h = el.getBoundingClientRect().height;
  if (!h) return done?.();
  const [a, b] = split(el, h);
  // Leaving runs the frames backwards with the same quick ease-out, so the list answers at once.
  const timing: KeyframeAnimationOptions = { duration: DURATION, easing: EASING, fill: leaving ? "forwards" : "none" };
  const order = (frames: Keyframe[]) => (leaving ? [...frames].reverse() : frames);
  const clip = [{ clipPath: `inset(${a}px 0 ${b}px 0)` }, { clipPath: "inset(0px 0 0px 0)" }];
  const extra: Animation[] = [];
  let main: Animation;

  if (el.tagName === "TR") {
    main = el.animate(order([{ ...clip[0], transform: `translateY(${-a}px)` }, { ...clip[1], transform: "translateY(0px)" }]), timing);
    for (let s = el.nextElementSibling; s; s = s.nextElementSibling) {
      extra.push((s as HTMLElement).animate(order([{ transform: `translateY(${-h}px)` }, { transform: "translateY(0px)" }]), timing));
    }
    // The table can't be shorter than its rows, so its box grows instead and moves what's below.
    const box = list.closest("table")?.parentElement;
    if (box) {
      const full = box.getBoundingClientRect().height;
      const overflow = box.style.overflow;
      box.style.overflow = "hidden";
      const grow = box.animate(order([{ height: `${full - h}px` }, { height: `${full}px` }]), timing);
      grow.finished.finally(() => (box.style.overflow = overflow)).catch(() => {});
      extra.push(grow);
    }
  } else {
    const style = getComputedStyle(el);
    const top = parseFloat(style.marginTop) || 0;
    const bottom = parseFloat(style.marginBottom) || 0;
    main = el.animate(
      order([
        { ...clip[0], marginTop: `${top - a}px`, marginBottom: `${bottom - b}px` },
        { ...clip[1], marginTop: `${top}px`, marginBottom: `${bottom}px` },
      ]),
      timing,
    );
  }

  main.finished
    .catch(() => {})
    .finally(() => {
      done?.();
      if (leaving) extra.forEach((x) => x.cancel());
    });
}

/** Puts a row that just left back where it was, inert, so it can animate out. */
function restore(list: HTMLElement, { node, next, prev }: Removed) {
  ghosts.add(node);
  node.inert = true;
  node.setAttribute("aria-hidden", "true");
  node.style.pointerEvents = "none";
  if (next && next.parentNode === list) list.insertBefore(node, next);
  else if (prev && prev.parentNode === list) list.insertBefore(node, prev.nextSibling);
  else list.appendChild(node);
  animate(list, node, true, () => node.remove());
}

export function startListMotion(root: Node = document.body) {
  const reduced = window.matchMedia("(prefers-reduced-motion: reduce)");
  const observer = new MutationObserver((records) => {
    if (reduced.matches) return;
    const changes = new Map<HTMLElement, { added: HTMLElement[]; removed: Removed[] }>();
    for (const r of records) {
      const list = r.target;
      if (!(list instanceof HTMLElement) || !list.hasAttribute("data-motion-list")) continue;
      let entry = changes.get(list);
      if (!entry) changes.set(list, (entry = { added: [], removed: [] }));
      r.addedNodes.forEach((n) => n instanceof HTMLElement && !ghosts.has(n) && entry.added.push(n));
      r.removedNodes.forEach((n) => n instanceof HTMLElement && !ghosts.has(n) && entry.removed.push({ node: n, next: r.nextSibling, prev: r.previousSibling }));
    }
    for (const [list, { added, removed }] of changes) {
      if (!list.isConnected) continue;
      // A row that was moved shows up as removed and added. Only real arrivals and departures animate.
      const left = removed.filter((x) => x.node.parentNode !== list && !added.includes(x.node));
      const joined = added.filter((n) => n.parentNode === list && !removed.some((x) => x.node === n));
      // One thing taking another's place, such as rows replacing an empty state, isn't an edit.
      if ((joined.length && left.length) || joined.length + left.length > MAX_CHANGES) continue;
      joined.forEach((n) => animate(list, n, false));
      left.forEach((x) => restore(list, x));
    }
  });
  observer.observe(root, { childList: true, subtree: true });
  return () => observer.disconnect();
}
