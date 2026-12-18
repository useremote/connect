// Builds the Remote Server window into dist/, which Tauri embeds in the binary. `--preview` builds a browser-only copy
// into preview/ whose CLI answers are mocked (src/preview.tsx), for visual checks; it is never shipped.
// Same toolchain as the dashboard: esbuild, Preact running Kumo, Tailwind for Kumo's classes.
import * as esbuild from "esbuild";
import { spawn } from "node:child_process";
import { copyFile, mkdir, readFile, rm, writeFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";

const root = new URL(".", import.meta.url).pathname.replace(/^\/([A-Za-z]:)/, "$1");
const preview = process.argv.includes("--preview");
const dist = join(root, preview ? "preview" : "dist");
const assets = join(dist, "assets");
const require = createRequire(import.meta.url);

// Kumo is written for React. Preact's compat layer runs it at a fraction of the size.
const alias = {
  react: "preact/compat",
  "react-dom": "preact/compat",
  "react-dom/client": "preact/compat/client",
  "react/jsx-runtime": "preact/jsx-runtime",
  "react/jsx-dev-runtime": "preact/jsx-runtime",
};

function run(cmd, args) {
  return new Promise((resolve, reject) => {
    const child = spawn(cmd, args, { cwd: root, stdio: ["ignore", "ignore", "pipe"] });
    let err = "";
    child.stderr.on("data", (d) => (err += d));
    child.on("close", (code) => (code === 0 ? resolve() : reject(new Error(err))));
  });
}

await rm(dist, { recursive: true, force: true });
await mkdir(assets, { recursive: true });

const result = await esbuild.build({
  entryPoints: { app: join(root, preview ? "src/preview.tsx" : "src/main.tsx") },
  bundle: true,
  format: "esm",
  target: "es2022",
  jsx: "automatic",
  jsxImportSource: "preact",
  alias,
  outdir: assets,
  minify: true,
  legalComments: "linked",
  define: { "process.env.NODE_ENV": '"production"' },
  metafile: true,
  logLevel: "warning",
});

// Tailwind scans only the Kumo files that ended up in the bundle.
const kumo = Object.keys(result.metafile.inputs).filter((f) => f.includes("node_modules/@cloudflare/kumo/dist/"));
const input = join(root, ".tailwind-input.css");
await writeFile(input, ['@import "./src/app.css";', ...kumo.map((f) => `@source "./${f}";`)].join("\n"));
try {
  const cli = join(dirname(require.resolve("@tailwindcss/cli/package.json")), "dist/index.mjs");
  await run(process.execPath, [cli, "-i", input, "-o", join(assets, "app.css"), "--minify"]);
} finally {
  await rm(input, { force: true });
}

await copyFile(require.resolve("@fontsource-variable/inter/files/inter-latin-wght-normal.woff2"), join(assets, "inter.woff2"));
await copyFile(require.resolve("@fontsource-variable/inter/LICENSE"), join(assets, "inter-license.txt"));

// Tauri adds the content security policy from tauri.conf.json.
await writeFile(
  join(dist, "index.html"),
  `<!doctype html>
<html lang="en" data-mode="dark" data-theme="kumo">
  <head>
    <meta charset="utf-8">
    <meta name="viewport" content="width=device-width, initial-scale=1">
    <meta name="color-scheme" content="dark">
    <title>${process.env.REMOTE_BUILD_CHANNEL === "dev" ? "Remote Server (Dev)" : preview ? "Remote Server (mocked preview)" : "Remote Server"}</title>
    <link rel="preload" href="/assets/inter.woff2" as="font" type="font/woff2" crossorigin>
    <link rel="stylesheet" href="/assets/app.css">
    <script type="module" src="/assets/app.js"></script>
  </head>
  <body>
    <div id="root"></div>
  </body>
</html>
`,
);

const size = async (f) => ((await readFile(join(assets, f))).length / 1024).toFixed(1);
console.log(`app.js ${await size("app.js")} KB, app.css ${await size("app.css")} KB`);
