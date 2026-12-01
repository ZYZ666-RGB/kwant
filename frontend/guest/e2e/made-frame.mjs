// pa12 P1: a bot-written pocket screen in its sandboxed frame, kwant's strip above it and the page's half of the
// postMessage bridge, in a real Chrome under the guest page's CSP (with G2's frame-src) and the app document's own
// hash-only policy, from the fake made box (fake/made.mjs, fake/made-app.mjs: kwant's real prelude + Mira's sample app).
// Fails on: frame attributes other than exactly sandbox="allow-scripts" allow="" referrerpolicy="no-referrer"; the strip
// not outside and above the frame; a message that should be dropped getting through (5 KB, the 11th in a second, from
// another window, `act` from the big screen, an ArrayBuffer inside an act); a sparse huge array stalling the page; a violation or a navigation not tearing the frame down; a new version not
// reloading it; a frame on the host remote; a CSP violation or page error on the page.
// Usage: PW_CORE=<playwright-core/index.mjs> CHROMIUM=<chrome> node guest/e2e/made-frame.mjs <out dir>
// Needs the built page in frontend/dist/pocket (npm run build:guest).
import fs from 'node:fs';
import path from 'node:path';
import { startFake } from '../fake/server.mjs';

const pw = await import(process.env.PW_CORE || 'playwright-core');
const out = path.resolve(process.argv[2] || 'guest-shots');
fs.mkdirSync(out, { recursive: true });
const fake = await startFake({ port: 0, actionDelayMs: 50, boot: true });
const origin = `http://127.0.0.1:${fake.port}`;
const browser = await pw.chromium.launch({ executablePath: process.env.CHROMIUM || undefined, args: ['--no-sandbox'] });
const problems = [];
const passed = [];
let n = 0;

const ok = (name, cond, detail = '') => (cond ? passed.push(name) : problems.push(`${name}${detail ? `: ${detail}` : ''}`));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function open(scene, { width = 390, height = 844, hash = '', pre = '' } = {}) {
  const mobile = width < 800;
  const ctx = await browser.newContext({ viewport: { width, height }, deviceScaleFactor: mobile ? 2 : 1, isMobile: mobile, hasTouch: mobile, locale: 'en-US', timezoneId: 'Europe/Ljubljana', reducedMotion: 'reduce' });
  await ctx.addInitScript(() => {
    window.__violations = [];
    document.addEventListener('securitypolicyviolation', (e) => window.__violations.push(`${e.violatedDirective} ${e.blockedURI || ''}`.trim()));
  });
  const page = await ctx.newPage();
  const log = [];
  page.on('pageerror', (e) => log.push(`pageerror: ${e.message}`));
  page.on('request', (r) => !r.url().startsWith(origin) && !r.url().startsWith('data:') && !r.url().startsWith('about:') && log.push(`off-origin: ${r.url()}`));
  const code = `${pre}made-${scene}--${++n}`;
  await page.goto(`${origin}/p/${code}${hash}`);
  return { ctx, page, log, code };
}

/** The app frame once its document drew (kwant's prelude handed it the state, shelf.js filled #tot). */
async function appFrame(page) {
  await page.waitForSelector('main[data-screen=live] iframe.mapp', { timeout: 15000 });
  for (let i = 0; i < 100; i++) {
    const f = page.frames().find((x) => /\/app\/\d+\/(phone|screen)$/.test(x.url()));
    if (f && (await f.evaluate(() => (document.getElementById('tot')?.textContent ?? '').length > 0).catch(() => false))) return f;
    await sleep(50);
  }
  throw new Error('the app frame never drew');
}

/** The page's own CSP violations and errors (the frame's are its own business: it gets torn down for them). */
async function clean(name, o) {
  const v = await o.page.evaluate(() => window.__violations);
  for (const x of [...o.log, ...v.map((s) => `csp: ${s}`)]) problems.push(`${name}: ${x}`);
}

const actions = (code) => fake.box(code).actions.filter((a) => !a.host);
const TV = { width: 1920, height: 1080, hash: '#screen=t', pre: 'screen-' };

try {
  // 1. Phone, 390 px: exact attributes, the strip outside and above the frame, the app drew from the real prelude.
  {
    const o = await open('custom');
    const p = o.page;
    const f = await appFrame(p);
    const attrs = await p.$eval('iframe.mapp', (el) => Object.fromEntries([...el.attributes].map((a) => [a.name, a.value])));
    const want = { sandbox: 'allow-scripts', allow: '', referrerpolicy: 'no-referrer', class: 'mapp' };
    ok('phone: frame attributes are exactly the four plus title and src', JSON.stringify(Object.keys(attrs).sort()) === JSON.stringify([...Object.keys(want), 'src', 'title'].sort()) && Object.entries(want).every(([k, v]) => attrs[k] === v), JSON.stringify(attrs));
    ok('phone: src is the live version for this surface', /^\/p\/made-custom--\d+\/app\/3\/phone$/.test(attrs.src), attrs.src);
    const geo = await p.evaluate(() => {
      const s = document.querySelector('.mstrip');
      const fr = document.querySelector('iframe.mapp');
      const r = (e) => e.getBoundingClientRect();
      return { strip: s && !fr.contains(s) && s.closest('main') === fr.closest('main'), stripBottom: s ? r(s).bottom : -1, frameTop: r(fr).top, frameBottom: r(fr).bottom, h: innerHeight, sideways: document.documentElement.scrollWidth > innerWidth, text: s?.textContent };
    });
    ok('phone: the strip is the page’s own, above the frame', geo.strip && geo.stripBottom <= geo.frameTop + 0.5, JSON.stringify(geo));
    ok('phone: the frame fills the rest of the screen, no sideways scroll', geo.frameBottom <= geo.h + 0.5 && geo.frameBottom > geo.h - 4 && !geo.sideways, JSON.stringify(geo));
    ok('phone: strip words', geo.text === "Made by Oleks's bot.Never type a password here.", geo.text);
    const books = await f.evaluate(() => document.querySelectorAll('#shelf .book').length);
    ok('phone: the app drew the box’s state', books > 0, String(books));
    const keys = await f.evaluate(() => new Promise((r) => kwant.onState((s) => r(Object.keys(s).sort().join(',')))));
    ok('phone: the frame gets only type/api/version/viewer/pocket/me/view', keys === 'api,me,pocket,type,version,view,viewer', keys);
    await p.waitForTimeout(250);
    await p.screenshot({ path: path.join(out, 'made-frame-phone-390.png') });

    // 2. The bridge. A real act from kwant.act reaches /action.
    const before = actions(o.code).length;
    await f.evaluate(() => kwant.act('vote', { collection: 'picks', values: { pick: 's2' } }));
    for (let i = 0; i < 40 && actions(o.code).length === before; i++) await sleep(25);
    const got = actions(o.code).slice(before);
    ok('bridge: a phone act reaches the box', got.length === 1 && got[0].name === 'vote', JSON.stringify(got));
    // 5 KB: dropped.
    let base = actions(o.code).length;
    await f.evaluate(() => parent.postMessage({ type: 'act', name: 'vote', body: { collection: 'picks', pad: 'x'.repeat(5000) } }, '*'));
    await sleep(300);
    ok('bridge: a 5 KB message is dropped', actions(o.code).length === base, String(actions(o.code).length - base));
    // From another window (the page itself, and a frame that isn't this one): dropped.
    await p.evaluate(() => window.postMessage({ type: 'act', name: 'vote', body: {} }, '*'));
    await p.evaluate(() => {
      const x = document.createElement('iframe');
      x.setAttribute('sandbox', 'allow-scripts');
      x.srcdoc = '';
      document.body.append(x);
      return new Promise((r) => x.addEventListener('load', r));
    }).catch(() => {});
    const other = p.frames().find((x) => x !== p.mainFrame() && x !== f);
    if (other) await other.evaluate(() => parent.postMessage({ type: 'violation', what: 'spoof' }, '*')).catch(() => {});
    await sleep(300);
    ok('bridge: messages from other windows are dropped', actions(o.code).length === base && (await p.$('iframe.mapp')) !== null);
    // 20 in one second: at most 10 get through.
    base = actions(o.code).length;
    await f.evaluate(() => { for (let i = 0; i < 20; i++) parent.postMessage({ type: 'act', name: 'vote', body: { collection: 'picks', values: { pick: 's1' } } }, '*'); });
    await sleep(1200);
    const burst = actions(o.code).length - base;
    ok('bridge: 20 messages in a second, at most 10 through', burst > 0 && burst <= 10, String(burst));
    // Cheap to send, costly to stringify (P1/qa.md F1): a sparse 2^26 array must not stall the page. The page is
    // pinged while the message lands; the worst answer must come in under 250 ms (unguarded it was 5.5 s).
    await sleep(1100);
    base = actions(o.code).length;
    await f.evaluate(() => parent.postMessage({ type: 'act', name: 'vote', body: { a: new Array(2 ** 26) } }, '*'));
    let worst = 0;
    for (let i = 0; i < 10; i++) {
      const t = Date.now();
      await Promise.race([p.evaluate(() => 1), sleep(3000)]);
      worst = Math.max(worst, Date.now() - t);
      await sleep(30);
    }
    ok('bridge: a sparse 2^26 array leaves the page responsive and is dropped', worst < 250 && actions(o.code).length === base, `${worst} ms, ${actions(o.code).length - base} through`);
    // Anything that stringifies to {} (an ArrayBuffer, Map, Date) would slip under a length cap: dropped.
    await f.evaluate(() => parent.postMessage({ type: 'act', name: 'vote', body: { collection: 'picks', blob: new ArrayBuffer(1 << 20) } }, '*'));
    await sleep(300);
    ok('bridge: an act carrying an ArrayBuffer never reaches the box', actions(o.code).length === base, String(actions(o.code).length - base));
    await clean('phone', o);

    // 3. A real CSP violation inside the frame (connect-src 'none'): the prelude reports it, the frame goes.
    await f.evaluate(() => fetch('/api/pocket/x/state').catch(() => {}));
    await p.waitForSelector('main[data-screen=stopped] [data-stopped]', { timeout: 5000 }).catch(() => {});
    const stopped = await p.evaluate(() => ({ frames: document.querySelectorAll('iframe.mapp').length, text: document.querySelector('[data-stopped]')?.textContent, strip: !!document.querySelector('.mstrip'), role: document.querySelector('[data-stopped]')?.getAttribute('role') }));
    ok('stop: a violation removes the frame and shows the stopped panel', stopped.frames === 0 && /This app stopped: it tried something it isn't allowed to\.kwant closed it\. Nothing else on this page changed\./.test(stopped.text ?? '') && stopped.strip && stopped.role === 'alert', JSON.stringify(stopped));
    await p.screenshot({ path: path.join(out, 'made-frame-stopped-390.png') });
    // A push for the same version keeps it stopped; a new version brings a fresh frame and the toast.
    fake.push(o.code, (b) => b.rows.picks.push({ id: 'p9', owner: 'g4', values: { pick: 's2' } }));
    await sleep(400);
    ok('stop: stays stopped on a push for the same version', (await p.$('iframe.mapp')) === null);
    fake.push(o.code, (b) => (b.appLive.version = 4));
    await p.waitForSelector('iframe.mapp[src$="/app/4/phone"]', { timeout: 5000 }).catch(() => {});
    const toast = await p.$eval('.toast.mtoast', (e) => e.textContent).catch(() => null);
    ok('version: a new live version gets a new frame and says so', (await p.$('iframe.mapp[src$="/app/4/phone"]')) !== null && toast === "Oleks's bot updated this app.", String(toast));
    await appFrame(p);
    await clean('phone after stop', o);
    await o.ctx.close();
  }

  // 4. A navigation inside the frame (a second load) tears it down too.
  {
    const o = await open('custom');
    const f = await appFrame(o.page);
    await f.evaluate(() => { location.href = location.href; });
    await o.page.waitForSelector('[data-stopped]', { timeout: 5000 }).catch(() => {});
    ok('stop: a second load (the frame navigated) removes it', (await o.page.$('iframe.mapp')) === null && (await o.page.$('[data-stopped]')) !== null);
    await clean('navigate', o);
    await o.ctx.close();
  }

  // 5. A version change while the frame is up: a new src, the old frame gone, the toast.
  {
    const o = await open('custom');
    const p = o.page;
    await appFrame(p);
    const first = await p.$('iframe.mapp');
    fake.push(o.code, (b) => (b.appLive.version = 5));
    await p.waitForSelector('iframe.mapp[src$="/app/5/phone"]', { timeout: 5000 }).catch(() => {});
    const count = await p.$$eval('iframe.mapp', (l) => l.length);
    const gone = await first.evaluate((e) => !e.isConnected).catch(() => true);
    ok('version: a push with a new version reloads the frame (one frame, new src)', count === 1 && gone && (await p.$('iframe.mapp[src$="/app/5/phone"]')) !== null, `${count} ${gone}`);
    // A push for the same version is only posted: the frame is not reloaded.
    const f5 = await appFrame(p);
    await f5.evaluate(() => { window.__mark = 1; });
    fake.push(o.code, (b) => b.rows.shelf.push({ id: 's7', owner: 'g2', values: { title: 'Kindred', genre: 'novel', author: 'Octavia E. Butler' } }));
    await sleep(500);
    const same = await f5.evaluate(() => [window.__mark, document.querySelectorAll('#shelf .book').length]).catch(() => [0, 0]);
    ok('version: other pushes reach the same frame without a reload', same[0] === 1 && same[1] >= 4, JSON.stringify(same));
    await clean('version', o);
    await o.ctx.close();
  }

  // 6. The strip's other words: no host name, and an app from a file.
  for (const [scene, want] of [['custom-noname', "Made by the host's bot.Never type a password here."], ['custom-file', 'From an app file Oleks added.Never type a password here.']]) {
    const o = await open(scene);
    await appFrame(o.page);
    const t = await o.page.$eval('.mstrip', (e) => e.textContent);
    ok(`strip: ${scene}`, t === want, t);
    await clean(scene, o);
    await o.ctx.close();
  }

  // 7. Big screen 1920x1080: the strip in the bar, the frame fills the rest; act from the screen is dropped.
  {
    const o = await open('custom', TV);
    const p = o.page;
    const f = await appFrame(p);
    const geo = await p.evaluate(() => {
      const s = document.querySelector('.mstrip.tv');
      const fr = document.querySelector('iframe.mapp');
      return { strip: s?.textContent, inBar: !!s?.closest('header.bar'), barBottom: document.querySelector('header.bar').getBoundingClientRect().bottom, top: fr.getBoundingClientRect().top, bottom: fr.getBoundingClientRect().bottom, h: innerHeight, src: fr.getAttribute('src') };
    });
    ok('screen: strip in the bar, frame under it to the bottom', geo.inBar && geo.strip === "Made by Oleks's bot" && geo.barBottom <= geo.top + 0.5 && Math.abs(geo.bottom - geo.h) < 2 && /\/app\/3\/screen$/.test(geo.src), JSON.stringify(geo));
    await p.waitForTimeout(250);
    await p.screenshot({ path: path.join(out, 'made-frame-screen-1920.png') });
    // Counted at the door (the fake refuses a screen's action before its box records it).
    const posts = () => fake.log.filter((l) => l === `POST /api/pocket/${o.code}/action`).length;
    const base = posts();
    await f.evaluate(() => parent.postMessage({ type: 'act', name: 'vote', body: { collection: 'picks', values: { pick: 's1' } } }, '*'));
    await sleep(400);
    ok('screen: act from the big screen is dropped', posts() === base, String(posts() - base));
    await clean('screen', o);
    await o.ctx.close();
  }

  // 8. Only the screen has code: the phone keeps the ready-made blocks and has no frame.
  {
    const o = await open('custom-screen');
    await o.page.waitForSelector('main[data-screen=live] [data-block]', { timeout: 15000 });
    ok('phone without code: blocks, no frame, no strip', (await o.page.$('iframe')) === null && (await o.page.$('.mstrip')) === null);
    await clean('custom-screen phone', o);
    await o.ctx.close();
  }

  // 9. The host remote never frames.
  {
    const o = await open('custom', { hash: '#remote=t', pre: 'remote-' });
    await o.page.waitForSelector('main[data-screen=live]', { timeout: 15000 });
    await sleep(300);
    ok('remote: no frame, no strip', (await o.page.$('iframe')) === null && (await o.page.$('.mstrip')) === null);
    await clean('remote', o);
    await o.ctx.close();
  }

  // 10. The app document is refused outside an iframe and for a version that isn't live.
  {
    const direct = await fetch(`${origin}/p/made-custom--1/app/3/phone`);
    const stale = await fetch(`${origin}/p/made-custom--1/app/2/phone`, { headers: { 'Sec-Fetch-Dest': 'iframe' } });
    ok('document: only for an iframe and the live version', direct.status === 404 && stale.status === 404, `${direct.status} ${stale.status}`);
  }
} catch (e) {
  problems.push(`crashed: ${e.stack || e}`);
} finally {
  await browser.close();
  await fake.close();
}

fs.writeFileSync(path.join(out, 'made-frame-results.json'), JSON.stringify({ passed, problems }, null, 2));
for (const p of passed) console.log(`ok   ${p}`);
for (const p of problems) console.log(`FAIL ${p}`);
console.log(`${passed.length} passed, ${problems.length} failed`);
process.exit(problems.length ? 1 : 0);
