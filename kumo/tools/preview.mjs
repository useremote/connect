// Build a self-contained comparison page: SVG (light/dark) next to HTML + Kumo CSS.
// Usage: node tools/preview.mjs <exports-dir> <out.html> [--stack] [component-filter...]
// --stack puts SVG light, SVG dark, HTML light and HTML dark (data-mode=dark) in
// one column, for wide components.
import fs from "node:fs"; import path from "node:path";
const [dir, out, ...rest] = process.argv.slice(2);
const stack = rest.includes("--stack");
const filters = rest.filter((a) => a !== "--stack");
const css = fs.readFileSync(path.join(dir, "css/kumo.css"), "utf8").replace(/([\d.]+)(d|s|l)?v[hw]/g, (m, n) => (n * 8) + "px");
let rows = "";
for (const comp of fs.readdirSync(path.join(dir, "svg/light"))) {
  if (filters.length && !filters.includes(comp)) continue;
  for (const f of fs.readdirSync(path.join(dir, "svg/light", comp))) {
    const n = f.replace(/\.svg$/, "");
    const l = fs.readFileSync(path.join(dir, "svg/light", comp, f), "utf8");
    const d = fs.readFileSync(path.join(dir, "svg/dark", comp, f), "utf8");
    const h = fs.readFileSync(path.join(dir, "html", comp, n + ".html"), "utf8");
    const w = (l.match(/width="([\d.]+)"/) || [])[1];
    if (stack) {
      const box = (x, dark) => `<div ${dark ? 'data-mode="dark" ' : ""}style="width:${w - 16}px;padding:8px;margin:4px 0;color-scheme:${dark ? "dark" : "light"};background:${dark ? "#161616" : "#fff"};color:var(--text-color-kumo-default);font-size:14px">${x}</div>`;
      rows += `<tr><th>${comp}<br><small>${n}</small></th><td><div style="background:#fff;display:inline-block">${l}</div><br><div style="background:#161616;display:inline-block">${d}</div><div style="font:600 11px sans-serif;margin-top:6px">HTML light / dark</div>${box(h, false)}${box(h, true)}</td></tr>`;
      continue;
    }
    rows += `<tr><th>${comp}<br><small>${n}</small></th><td class=l>${l}</td><td class=d>${d}</td><td class=r><div style="width:${w - 16}px;padding:8px">${h}</div></td></tr>`;
  }
}
fs.writeFileSync(out, `<!DOCTYPE html><html><head><meta charset=utf-8><style>${css}</style><style>body{margin:0;font-family:-apple-system,"Segoe UI",sans-serif;font-size:12px}table{border-collapse:collapse}td,th{border:1px solid #ddd;padding:6px;vertical-align:top;text-align:left}th{width:90px;font-weight:600}td.l,td.r{background:#fafafa}td.r{color:var(--text-color-kumo-default);font-size:14px}td.d{background:#1a1a1a}td svg{display:block}</style></head><body><table><tr><th></th><th>SVG light</th><th>SVG dark</th><th>HTML + Kumo CSS</th></tr>${rows}</table></body></html>`);
console.log("wrote", out, rows.length);
