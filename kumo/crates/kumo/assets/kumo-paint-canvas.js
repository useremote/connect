// Reference renderer for Kumo paint trees (`kumo paint`, `exports/paint/**.json`)
// on a Canvas 2D context. It shows how to draw the format on any platform:
// every operation maps to a rounded rect, a path, text or an SVG fragment.
//
//   import { drawPaintTree } from "./kumo-paint-canvas.js";
//   await drawPaintTree(canvas.getContext("2d"), tree, { scale: devicePixelRatio });

const FONTS = {
  sans: 'Inter, -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif',
  mono: '"JetBrains Mono", ui-monospace, SFMono-Regular, Menlo, Consolas, monospace',
};

/** Append a rounded-rect subpath (grown outward by `grow`). Callers begin the path. */
function rrect(ctx, [x, y, w, h], r = [0, 0, 0, 0], grow = 0) {
  const max = Math.max(0, Math.min(w + 2 * grow, h + 2 * grow) / 2);
  const [tl, tr, br, bl] = r.map((v) => Math.min(max, Math.max(0, v + (v > 0 ? grow : 0))));
  x -= grow; y -= grow; w += 2 * grow; h += 2 * grow;
  ctx.moveTo(x + tl, y);
  ctx.lineTo(x + w - tr, y);
  ctx.arcTo(x + w, y, x + w, y + tr, tr);
  ctx.lineTo(x + w, y + h - br);
  ctx.arcTo(x + w, y + h, x + w - br, y + h, br);
  ctx.lineTo(x + bl, y + h);
  ctx.arcTo(x, y + h, x, y + h - bl, bl);
  ctx.lineTo(x, y + tl);
  ctx.arcTo(x, y, x + tl, y, tl);
  ctx.closePath();
}

function svgImage(viewBox, body, w, h) {
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}" viewBox="${viewBox.join(" ")}" overflow="visible">${body}</svg>`;
  return new Promise((resolve) => {
    const img = new Image();
    img.onload = () => resolve(img);
    img.onerror = () => resolve(null);
    img.src = "data:image/svg+xml;charset=utf-8," + encodeURIComponent(svg);
  });
}

async function drawNode(ctx, n) {
  ctx.save();
  if (n.type === "box") {
    const [x, y, w, h] = n.rect;
    const r = n.radius ?? [0, 0, 0, 0];
    if (n.opacity !== undefined) ctx.globalAlpha *= n.opacity;
    if (n.transform) {
      const [tx, ty] = n.transform.translate;
      ctx.translate(tx, ty);
      if (n.transform.rotate) {
        ctx.translate(x + w / 2, y + h / 2);
        ctx.rotate((n.transform.rotate * Math.PI) / 180);
        ctx.translate(-(x + w / 2), -(y + h / 2));
      }
    }
    for (const s of (n.shadows ?? []).filter((s) => !s.inset)) {
      ctx.save();
      ctx.shadowColor = s.color; ctx.shadowBlur = s.blur; ctx.shadowOffsetX = s.x; ctx.shadowOffsetY = s.y;
      ctx.fillStyle = s.color;
      ctx.beginPath(); rrect(ctx, n.rect, r, s.spread);
      ctx.fill();
      ctx.restore();
    }
    if (n.ring && !n.ring.inset) {
      ctx.fillStyle = n.ring.color;
      ctx.beginPath(); rrect(ctx, n.rect, r, n.ring.width);
      rrect(ctx, n.rect, r, 0);
      ctx.fill("evenodd");
    }
    if (n.background) { ctx.fillStyle = n.background; ctx.beginPath(); rrect(ctx, n.rect, r); ctx.fill(); }
    if (n.gradient) {
      const a = ((n.gradient.angle - 90) * Math.PI) / 180;
      const cx = x + w / 2, cy = y + h / 2;
      const len = Math.abs(w * Math.cos(a)) / 2 + Math.abs(h * Math.sin(a)) / 2;
      const g = ctx.createLinearGradient(cx - Math.cos(a) * len, cy - Math.sin(a) * len, cx + Math.cos(a) * len, cy + Math.sin(a) * len);
      n.gradient.stops.forEach((c, i, all) => g.addColorStop(all.length > 1 ? i / (all.length - 1) : 0, c));
      ctx.fillStyle = g; ctx.beginPath(); rrect(ctx, n.rect, r); ctx.fill();
    }
    for (const s of (n.shadows ?? []).filter((s) => s.inset)) {
      ctx.save();
      ctx.beginPath(); rrect(ctx, n.rect, r); ctx.clip();
      ctx.shadowColor = s.color; ctx.shadowBlur = s.blur; ctx.shadowOffsetX = s.x; ctx.shadowOffsetY = s.y;
      ctx.fillStyle = s.color;
      ctx.beginPath(); ctx.rect(x - 100, y - 100, w + 200, h + 200);
      rrect(ctx, n.rect, r, -s.spread);
      ctx.fill("evenodd");
      ctx.restore();
    }
    if (n.border) {
      const [t, rt, b, l] = n.border.widths;
      ctx.fillStyle = n.border.color;
      if (t === rt && t === b && t === l) {
        ctx.beginPath(); rrect(ctx, n.rect, r); rrect(ctx, [x + t, y + t, w - 2 * t, h - 2 * t], r.map((v) => Math.max(0, v - t))); ctx.fill("evenodd");
      } else {
        ctx.save(); ctx.beginPath(); rrect(ctx, n.rect, r); ctx.clip();
        if (t) ctx.fillRect(x, y, w, t);
        if (b) ctx.fillRect(x, y + h - b, w, b);
        if (l) ctx.fillRect(x, y, l, h);
        if (rt) ctx.fillRect(x + w - rt, y, rt, h);
        ctx.restore();
      }
    }
    if (n.ring && n.ring.inset) {
      ctx.fillStyle = n.ring.color;
      ctx.beginPath(); rrect(ctx, n.rect, r); rrect(ctx, n.rect, r, -n.ring.width); ctx.fill("evenodd");
    }
    if (n.clip) { ctx.beginPath(); rrect(ctx, n.rect, r); ctx.clip(); }
    const kids = [...(n.children ?? [])];
    for (const c of kids) await drawNode(ctx, c);
    if (n.outline) {
      ctx.strokeStyle = n.outline.color; ctx.lineWidth = n.outline.width;
      ctx.beginPath(); rrect(ctx, n.rect, r, n.outline.offset + n.outline.width / 2); ctx.stroke();
    }
  } else if (n.type === "text") {
    for (const run of n.runs) {
      ctx.fillStyle = run.color;
      if (run.path) { ctx.fill(new Path2D(run.path)); }
      else {
        ctx.font = `${run.weight} ${run.size}px ${FONTS[run.family] ?? FONTS.sans}`;
        ctx.textBaseline = "alphabetic";
        ctx.fillText(run.text, run.x, run.baseline, run.width + 2);
      }
      if (run.underline) ctx.fillRect(run.x, run.baseline + 2, run.width, 1);
    }
  } else if (n.type === "icon" && n.path) {
    const [x, y, w] = n.rect;
    ctx.translate(x, y); ctx.scale(w / 256, w / 256);
    ctx.fillStyle = n.fill; ctx.fill(new Path2D(n.path));
  } else if (n.type === "vector") {
    const [x, y, w, h] = n.rect;
    const img = await svgImage(n.viewBox, n.svg, w, h);
    if (img) ctx.drawImage(img, x, y, w, h);
  }
  ctx.restore();
}

/** Draw a paint tree. `pad` adds a margin; `scale` renders at a device pixel ratio. */
export async function drawPaintTree(ctx, tree, { scale = 1, pad = 8 } = {}) {
  const c = ctx.canvas;
  c.width = Math.ceil((tree.width + pad * 2) * scale);
  c.height = Math.ceil((tree.height + pad * 2) * scale);
  c.style.width = tree.width + pad * 2 + "px";
  c.style.height = tree.height + pad * 2 + "px";
  ctx.setTransform(scale, 0, 0, scale, pad * scale, pad * scale);
  await drawNode(ctx, tree.root);
}
