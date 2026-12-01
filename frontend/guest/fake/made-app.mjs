// pa12 P1: the fake guest port's copy of L5's app document route, GET /p/<code>/app/<version>/<surface>
// (src/pocket/guest.rs `app_document`, src/pocket/made/versions.rs `document`/`csp`). The prelude and pocket.css are
// read from the Rust sources, so the frame runs kwant's real prelude under the real hash-only policy. The app itself is
// Mira's M1 sample ("Book swap: next read", pa12/M1/design: shelf.js, shelf.css, app-phone.html, app-screen.html),
// standing in for bot-written code. Book titles and names are sample data.
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const here = (p) => fileURLToPath(new URL(p, import.meta.url));
const rust = readFileSync(here('../../../src/pocket/made/versions.rs'), 'utf8');
export const PRELUDE = rust.match(/pub const PRELUDE: &str = r#"([\s\S]*?)"#;/)[1];
export const POCKET_CSS = readFileSync(here('../../../src/pocket/made/pocket.css'), 'utf8');
export const PERMISSIONS_POLICY = rust
  .match(/pub const PERMISSIONS_POLICY: &str = "([\s\S]*?)";/)[1]
  .replace(/\\\n\s*/g, '');

const sha = (s) => createHash('sha256').update(s, 'utf8').digest('base64');
const lf = (s) => s.replace(/\r\n?/g, '\n');

const APP = {
  js: readFileSync(here('./made-app/shelf.js'), 'utf8'),
  css: readFileSync(here('./made-app/shelf.css'), 'utf8'),
  phone: readFileSync(here('./made-app/phone.html'), 'utf8'),
  screen: readFileSync(here('./made-app/screen.html'), 'utf8'),
};

/** versions.rs `document` + `csp` for one surface (the same strings, the same hashes). */
export function appDocument(surface, app = APP) {
  const css = lf(app.css);
  const js = lf(app.js);
  const doc = `<!doctype html><html data-surface="${surface}"><head><meta charset="utf-8"><script>${PRELUDE}</script><style>${POCKET_CSS}</style><style>${css}</style></head><body>${app[surface]}<script>${js}</script></body></html>`;
  const csp =
    `sandbox allow-scripts; default-src 'none'; script-src 'sha256-${sha(PRELUDE)}' 'sha256-${sha(js)}'; style-src 'sha256-${sha(POCKET_CSS)}' 'sha256-${sha(css)}'; ` +
    "img-src data: blob:; font-src data:; connect-src 'none'; media-src 'none'; frame-src 'none'; worker-src 'none'; " +
    "object-src 'none'; form-action 'none'; base-uri 'none'; frame-ancestors 'self'; require-trusted-types-for 'script'";
  return { doc, csp };
}

/** guest.rs `app_document_inner`: an iframe's request for the live version and a surface it has, else the guest 404. */
export function serveApp(box, version, surface, dest) {
  if (dest !== 'iframe') return null;
  if (!/^[1-9][0-9]{0,8}$/.test(version) || !['phone', 'screen'].includes(surface)) return null;
  if (!box?.appLive || String(box.appLive.version) !== version || !box.appLive.custom.includes(surface)) return null;
  const { doc, csp } = appDocument(surface);
  return {
    body: doc,
    headers: {
      'Content-Type': 'text/html; charset=utf-8',
      'Cache-Control': 'private, no-cache',
      'Content-Security-Policy': csp,
      'Permissions-Policy': PERMISSIONS_POLICY,
      'X-DNS-Prefetch-Control': 'off',
      'Cross-Origin-Resource-Policy': 'same-origin',
      'X-Content-Type-Options': 'nosniff',
      'Referrer-Policy': 'no-referrer',
    },
  };
}
