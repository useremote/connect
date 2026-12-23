/* kumo-elements.js: behavior for HTML rendered by kumo-rs. No dependencies.
 * Styling comes from Kumo's CSS through data-* and ARIA attributes, the same
 * hooks Base UI sets in the React components. */
(() => {
  const swap = (root, on) => {
    for (const el of [root, ...root.querySelectorAll("[data-kumo-on],[data-kumo-off]")]) {
      const add = (on ? el.dataset.kumoOn : el.dataset.kumoOff) || "";
      const del = (on ? el.dataset.kumoOff : el.dataset.kumoOn) || "";
      if (del) el.classList.remove(...del.split(/\s+/).filter(Boolean));
      if (add) el.classList.add(...add.split(/\s+/).filter(Boolean));
    }
  };
  const setChecked = (el, on) => {
    el.setAttribute("aria-checked", String(on));
    el.toggleAttribute("data-checked", on);
    el.toggleAttribute("data-unchecked", !on);
    for (const c of el.querySelectorAll("span,div")) {
      c.toggleAttribute("data-checked", on);
      c.toggleAttribute("data-unchecked", !on);
      if (c.classList.contains("data-[unchecked]:invisible")) c.classList.toggle("invisible", !on);
    }
    swap(el, on);
  };
  document.addEventListener("click", (ev) => {
    const t = ev.target instanceof Element ? ev.target : null;
    if (!t) return;
    const ctl = t.closest('[role=switch],[role=checkbox],[role=radio],label');
    let control = ctl;
    if (ctl && ctl.tagName === "LABEL") control = ctl.querySelector("[role=switch],[role=checkbox],[role=radio]");
    if (control && !control.hasAttribute("disabled") && !control.hasAttribute("data-disabled")) {
      const role = control.getAttribute("role");
      if (role === "radio") {
        const group = control.closest("[role=radiogroup]");
        for (const r of group ? group.querySelectorAll("[role=radio]") : [control]) {
          setChecked(r, r === control);
          const lbl = r.closest("label");
          if (lbl) for (const x of [lbl]) x.toggleAttribute("data-checked", r === control);
        }
      } else {
        setChecked(control, control.getAttribute("aria-checked") !== "true");
      }
      ev.preventDefault();
      return;
    }
    const trig = t.closest("[aria-expanded][data-kumo-part=default-trigger],[data-kumo-toggle]");
    if (trig) {
      const open = trig.getAttribute("aria-expanded") !== "true";
      trig.setAttribute("aria-expanded", String(open));
      trig.toggleAttribute("data-panel-open", open);
      const panel = trig.nextElementSibling;
      if (panel) panel.hidden = !open;
      return;
    }
    const tab = t.closest("[role=tab]");
    if (tab) {
      const list = tab.closest("[role=tablist]");
      for (const x of list.querySelectorAll("[role=tab]")) {
        const on = x === tab;
        x.setAttribute("aria-selected", String(on));
        x.toggleAttribute("data-selected", on);
        x.toggleAttribute("data-active", on);
        swap(x, on);
      }
      return;
    }
    const opener = t.closest("[data-kumo-open]");
    if (opener) {
      const d = document.getElementById(opener.dataset.kumoOpen);
      if (d && d.showModal) d.showModal();
      return;
    }
    const closer = t.closest("[data-kumo-close]");
    if (closer) {
      closer.closest("dialog")?.close();
      return;
    }
    const copy = t.closest("[data-kumo-copy]");
    if (copy) {
      navigator.clipboard?.writeText(copy.dataset.kumoCopy || "");
      copy.setAttribute("data-copied", "");
      setTimeout(() => copy.removeAttribute("data-copied"), 1000);
      return;
    }
    const reveal = t.closest("[data-kumo-reveal]");
    if (reveal) {
      const input = reveal.parentElement?.querySelector("input");
      if (input) input.type = input.type === "password" ? "text" : "password";
    }
  });
  document.addEventListener("keydown", (ev) => {
    if (ev.key !== "ArrowRight" && ev.key !== "ArrowLeft") return;
    const tab = document.activeElement?.closest?.("[role=tab]");
    if (!tab) return;
    const tabs = [...tab.closest("[role=tablist]").querySelectorAll("[role=tab]")];
    const next = tabs[(tabs.indexOf(tab) + (ev.key === "ArrowRight" ? 1 : tabs.length - 1)) % tabs.length];
    next.focus();
    next.click();
  });
})();
