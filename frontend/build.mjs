import { copyFile, mkdir, readFile, writeFile } from 'node:fs/promises';
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { Button } from '@cloudflare/kumo/components/button';
import { Text } from '@cloudflare/kumo/components/text';

const title = 'Remote';
const dashboards = [
  { label: 'MeshCentral', href: '/mesh/' },
  { label: 'LuminalShine', href: '/luminal/' },
  { label: 'Moonlight', href: '/moonlight/' },
];

const chooser = createElement(
  'main',
  null,
  createElement(Text, { as: 'h1', variant: 'heading' }, title),
  createElement(
    'nav',
    { 'aria-label': 'Remote dashboards' },
    dashboards.map(({ label, href }) => createElement(
      'form',
      { key: href, action: href, method: 'get' },
      createElement(Button, { type: 'submit', variant: 'primary' }, label),
    )),
  ),
);

// Move Kumo's shared primary-button styles into the stylesheet for Caddy's CSP.
const markup = renderToStaticMarkup(chooser);
const primaryStyle = markup.match(/<button\b[^>]*?( style="([^"]+)")/);
const chooserMarkup = primaryStyle ? markup.replaceAll(primaryStyle[1], '') : markup;
const primaryButtonStyles = primaryStyle ? `nav button { ${primaryStyle[2]} }\n` : '';

const html = `<!doctype html>
<html lang="en">
  <head>
    <meta charset="utf-8">
    <meta name="viewport" content="width=device-width, initial-scale=1">
    <meta name="color-scheme" content="light dark">
    <title>${title}</title>
    <link rel="stylesheet" href="/chooser.css">
  </head>
  <body>
    ${chooserMarkup}
  </body>
</html>
`;

const kumoStyles = new URL(import.meta.resolve('@cloudflare/kumo/styles/standalone'));
const layoutStyles = new URL('./chooser.css', import.meta.url);
const [kumo, layout] = await Promise.all([
  readFile(kumoStyles, 'utf8'),
  readFile(layoutStyles, 'utf8'),
]);

const output = new URL('./dist/', import.meta.url);
const interFont = new URL(import.meta.resolve('@fontsource-variable/inter/files/inter-latin-wght-normal.woff2'));
const interLicense = new URL(import.meta.resolve('@fontsource-variable/inter/LICENSE'));
await mkdir(output, { recursive: true });
await copyFile(interFont, new URL('inter-latin.woff2', output));
await copyFile(interLicense, new URL('inter-license.txt', output));
await writeFile(new URL('chooser.css', output), `${kumo}\n${layout}\n${primaryButtonStyles}`);
await writeFile(new URL('index.html', output), html);
