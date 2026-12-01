// trip-split-kit: the Split costs guest page in a real Chrome under exactly pa1's pocket CSP, from the fake split box
// (fake/split.mjs) in Juno's split.rs shapes (impl.md). Shoots design.md's G1-G22 at 390 px (2x) and the join at 1440.
// Fails on: a CSP violation or page error, a request that is not same-origin, sideways scrolling, a visible tap target
// under 44 px, internal words on screen, a euro sign on a zloty trip, animation under reduced motion, a resend that
// makes a second cost.
// Usage: PW_CORE=<playwright-core/index.mjs> CHROMIUM=<chrome> node guest/e2e/split.mjs <out dir>
// Needs the built page in frontend/dist/pocket (npm run build:guest).
import fs from 'node:fs';
import path from 'node:path';
import { startFake } from '../fake/server.mjs';
import { CSP } from '../fake/views.mjs';

const pw = await import(process.env.PW_CORE || 'playwright-core');
const out = path.resolve(process.argv[2] || 'guest-shots');
fs.mkdirSync(out, { recursive: true });
const fake = await startFake({ port: 0, actionDelayMs: 200 });
const origin = `http://127.0.0.1:${fake.port}`;
const browser = await pw.chromium.launch({ executablePath: process.env.CHROMIUM || undefined, args: ['--no-sandbox'] });
const problems = [];
const results = {};

async function newPage({ width = 390, height = 844, reduced = false } = {}) {
  const mobile = width < 800;
  const ctx = await browser.newContext({
    viewport: { width, height }, deviceScaleFactor: mobile ? 2 : 1, isMobile: mobile, hasTouch: mobile, locale: 'en-US', timezoneId: 'Europe/Lisbon',
    reducedMotion: reduced ? 'reduce' : 'no-preference',
  });
  await ctx.addInitScript(() => {
    window.__violations = [];
    document.addEventListener('securitypolicyviolation', (e) => window.__violations.push(`${e.violatedDirective} ${e.blockedURI || ''}`.trim()));
  });
  const page = await ctx.newPage();
  const log = [];
  page.on('console', (m) => {
    if (/Content.Security.Policy|Refused to/i.test(m.text())) log.push(`console: ${m.text()}`);
  });
  page.on('pageerror', (e) => log.push(`pageerror: ${e.message}`));
  page.on('request', (r) => {
    const u = r.url();
    if (!u.startsWith('http://127.0.0.1:') && !u.startsWith('ws://127.0.0.1:') && !u.startsWith('data:')) log.push(`third-party request: ${u}`);
  });
  return { ctx, page, log };
}

async function check(name, page, log, width) {
  for (const x of await page.evaluate(() => window.__violations)) problems.push(`${name}: CSP violation: ${x}`);
  for (const x of log.splice(0)) problems.push(`${name}: ${x}`);
  const layout = await page.evaluate(() => {
    const small = [];
    for (const el of document.querySelectorAll('button, input:not(.vh):not([type="checkbox"]):not([type="radio"]), a, label:has(input[type="checkbox"]), label:has(input[type="radio"])')) {
      const r = el.getBoundingClientRect();
      if (!r.width || !r.height || getComputedStyle(el).visibility === 'hidden' || el.closest('[inert]')) continue;
      if (r.height < 44 || r.width < 44) small.push(`${el.tagName.toLowerCase()}.${el.className} "${(el.textContent || '').trim().slice(0, 24)}" ${Math.round(r.width)}x${Math.round(r.height)}`);
    }
    const clipped = [...document.querySelectorAll('main *')].filter((el) => {
      const r = el.getBoundingClientRect();
      return r.width && r.right > document.documentElement.clientWidth + 1 && getComputedStyle(el).position !== 'fixed';
    }).map((el) => `${el.tagName.toLowerCase()}.${el.className}`);
    return { scrollWidth: document.documentElement.scrollWidth, small, clipped: clipped.slice(0, 5) };
  });
  if (layout.scrollWidth > width) problems.push(`${name}: scrolls sideways at ${width} (${layout.scrollWidth} px)`);
  for (const s of layout.small) problems.push(`${name}: tap target under 44 px: ${s}`);
  for (const s of layout.clipped) problems.push(`${name}: runs past the right edge: ${s}`);
  const txt = await page.evaluate(() => document.body.innerText);
  if (/undefined|\bnull\b|NaN|\[object/.test(txt)) problems.push(`${name}: internal words on screen`);
}

async function shot(page, log, file, { width = 390 } = {}) {
  await page.waitForTimeout(300);
  await page.screenshot({ path: path.join(out, `${file}.png`), fullPage: true });
  await check(file, page, log, width);
  results[file] = await page.getAttribute('[data-screen]', 'data-screen').catch(() => null);
}

let fresh = 0;
/** One scene in its own browser context; seated scenes get pa1's seat cookie like a phone that joined before. */
const go = async (scene, screen, { seated = true, ...opts } = {}) => {
  const p = await newPage(opts);
  const code = `split-${scene}--${++fresh}`;
  if (seated) await p.ctx.addCookies([{ name: `kp_${code}`, value: 'fake', url: `${origin}/api/pocket/${code}` }]);
  const res = await p.page.goto(`${origin}/p/${code}`);
  if (res.headers()['content-security-policy'] !== CSP) problems.push(`${code}: wrong CSP header`);
  try {
    await p.page.waitForSelector(`main.split[data-screen="${screen}"]`, { timeout: 15000 });
  } catch {
    problems.push(`${code}: never showed ${screen} (showing ${await p.page.getAttribute('[data-screen]', 'data-screen').catch(() => '?')})`);
  }
  return { ...p, code };
};
const want = async (page, sel, what, timeout = 8000) => {
  try {
    await page.waitForSelector(sel, { timeout });
    return true;
  } catch {
    problems.push(`${what} (${sel}) not shown`);
    return false;
  }
};
/** A visually hidden checkbox or radio is ticked through its label, the way a finger does. */
const tap = (page, k) => page.click(`label:has([data-k="${k}"])`);
const text = (page) => page.evaluate(() => document.body.innerText);

// G1 join: pick Ana, a look, a PIN; then the trip opens. The same lobby at 1440.
{
  const { ctx, page, log, code } = await go('join', 'join', { seated: false });
  await shot(page, log, 'g01-join');
  await page.click('[data-name="m2"]');
  await page.click('[data-avatar]:not([aria-disabled="true"])');
  await page.fill('#sp-pin', '1234');
  await shot(page, log, 'g01-join-filled');
  await page.click('[data-join]');
  await want(page, 'main.split[data-screen="trip"]', 'g01 → trip after Join');
  if (fake.box(code).me !== 'm2') problems.push('g01: the box did not seat Ana');
  await ctx.close();
}
{
  const { ctx, page, log } = await go('join', 'join', { seated: false, width: 1440, height: 900 });
  await shot(page, log, 'g01-join-1440', { width: 1440 });
  await ctx.close();
}
// G2 open list: Already in + Your first name.
{
  const { ctx, page, log } = await go('open', 'join', { seated: false });
  await want(page, '#sp-name', 'g02 first name field');
  await page.fill('#sp-name', 'Rui');
  await shot(page, log, 'g02-join-open-list');
  await ctx.close();
}
// G3 name taken (409 name_taken).
{
  const { ctx, page, log } = await go('taken', 'join', { seated: false });
  await page.click('[data-name="m5"]');
  await page.click('[data-avatar]:not([aria-disabled="true"])').catch(() => {});
  await page.fill('#sp-pin', '1234');
  await page.click('[data-join]');
  await want(page, '[data-taken]', 'g03 name taken notice');
  await shot(page, log, 'g03-name-taken');
  await ctx.close();
}
// G4 no costs yet.
{
  const { ctx, page, log } = await go('empty', 'trip');
  await want(page, '[data-empty]', 'g04 empty state');
  await shot(page, log, 'g04-costs-empty');
  await ctx.close();
}
// G5 costs, G6 add, G7 leftover cent, G8 errors; G9 my cost, G10 delete sheet, G11 someone else's; G13 balances;
// G14 settle up, G15 mark paid, G16 after.
{
  const { ctx, page, log, code } = await go('costs', 'trip');
  await shot(page, log, 'g05-costs');
  await page.click('[data-add]');
  await want(page, 'main.split[data-screen="form"]', 'g06 form');
  await page.fill('#sp-what', 'Tram 28 again');
  await page.fill('#sp-amt', '31,80');
  for (const id of ['m1', 'm5']) await tap(page, `sp-in-${id}`);
  await page.waitForTimeout(150);
  if (!/€31\.80 ÷ 3 = €10\.60 each/.test(await page.textContent('[data-eq]'))) problems.push(`g06: equation "${await page.textContent('[data-eq]')}"`);
  await shot(page, log, 'g06-add');
  await page.fill('#sp-amt', '100');
  await tap(page, 'sp-paid-m3');
  await tap(page, 'sp-in-m2');
  await tap(page, 'sp-in-m4');
  await tap(page, 'sp-in-m1');
  await tap(page, 'sp-in-m5');
  await page.waitForTimeout(150);
  if (!/leftover cent goes to whoever paid/.test(await page.textContent('[data-eq]'))) problems.push(`g07: equation "${await page.textContent('[data-eq]')}"`);
  await shot(page, log, 'g07-add-rounding');
  await page.fill('#sp-amt', '1.234,50');
  await page.click('[data-save]');
  await want(page, '#sp-err-amount', 'g08 amount error');
  await shot(page, log, 'g08-add-errors');
  await page.click('[data-close]');
  await want(page, 'main.split[data-screen="trip"]', 'g08 → back to the list');
  await page.click('[data-cost="c4"]');
  await want(page, '[data-edit]', 'g09 Edit on my own cost');
  await shot(page, log, 'g09-cost-mine');
  await page.click('[data-delete]');
  await want(page, '[data-sheet="delete"]', 'g10 delete sheet');
  await shot(page, log, 'g10-cost-delete');
  await page.click('[data-no]');
  await page.click('[data-close]');
  await want(page, 'main.split[data-screen="trip"]', 'g10 → back to the list');
  await page.click('[data-cost="c6"]');
  await want(page, 'main.split[data-screen="cost"]', 'g11 cost page');
  if (await page.$('[data-edit]')) problems.push("g11: Edit on someone else's cost");
  await shot(page, log, 'g11-cost-other');
  await page.click('[data-close]');
  await page.click('[data-tab="balances"]');
  await shot(page, log, 'g13-balances');
  await page.click('[data-tab="settle"]');
  await shot(page, log, 'g14-settle');
  await page.click('[data-mark="m2-m1"]');
  await want(page, '[data-sheet="paid"]', 'g15 mark-paid sheet');
  await shot(page, log, 'g15-mark-paid');
  await page.click('[data-yes]');
  await want(page, '[data-paid]', 'g16 marked paid card');
  await shot(page, log, 'g16-after-paid');
  if (fake.box(code).payments.length !== 1) problems.push('g16: the box has no payment');
  await ctx.close();
}
// G12 the host on their own page: Edit/Delete on any cost.
{
  const { ctx, page, log } = await go('host', 'trip');
  await page.click('[data-cost="c6"]');
  await want(page, '[data-edit]', 'g12 Edit on any cost for the host');
  await shot(page, log, 'g12-cost-host');
  await ctx.close();
}
// G17 all settled: one holo.
{
  const { ctx, page, log } = await go('settled', 'trip');
  await page.click('[data-tab="settle"]');
  await want(page, '[data-square]', 'g17 square panel');
  const holo = await page.$$('[data-sticker="holo"]');
  if (holo.length !== 1) problems.push(`g17: ${holo.length} holo stickers (want 1)`);
  await shot(page, log, 'g17-all-settled');
  await ctx.close();
}
// G18 locked.
{
  const { ctx, page, log } = await go('locked', 'trip');
  await want(page, '[data-locked]', 'g18 locked band');
  if (await page.$('[data-add]')) problems.push('g18: Add on a locked trip');
  await shot(page, log, 'g18-locked');
  await ctx.close();
}
// G19 not saved: the box refuses add_cost twice (asleep); the cost waits on this phone and goes once.
{
  const { ctx, page, log, code } = await go('offline', 'trip');
  await page.click('[data-add]');
  await page.fill('#sp-what', 'Ice cream');
  await page.fill('#sp-amt', '9,60');
  await page.click('[data-save]');
  await want(page, '[data-not-saved]', 'g19 not saved notice');
  await shot(page, log, 'g19-not-saved');
  // Two more tries: the reconnect path (Try again) instead of waiting 2 x 20 s.
  for (let i = 0; i < 2 && (await page.$('[data-retry]')); i++) {
    await page.click('[data-retry]').catch(() => {});
    await page.waitForTimeout(700);
  }
  await want(page, 'main.split[data-screen="trip"]', 'g19 saved after the box came back', 45000);
  const box = fake.box(code);
  const ice = box.costs.filter((c) => c.what === 'Ice cream');
  if (ice.length !== 1) problems.push(`g19: ${ice.length} Ice cream costs in the box (want 1)`);
  await ctx.close();
}
// G20 changed under you.
{
  const { ctx, page, log } = await go('changed', 'trip');
  await want(page, '[data-band]', 'g20 status band');
  await shot(page, log, 'g20-changed');
  await ctx.close();
}
// G21 the host's computer is asleep. Cold (nothing answers): the shared away page every kit shows, before the page
// knows the kit. Late (the kit is known): the split page's own G21 with Try now.
{
  const { ctx, page, log } = await newPage();
  await page.goto(`${origin}/p/split-away--${++fresh}`);
  await want(page, 'main[data-screen="away"]', 'g21 cold away page', 15000);
  await shot(page, log, 'g21-away-cold');
  await ctx.close();
}
{
  const { ctx, page, log } = await go('awayLate', 'away');
  await want(page, '[data-try]', 'g21 Try now');
  await shot(page, log, 'g21-away');
  await ctx.close();
}
// G22 ended, settled (holo) and not settled (no holo).
{
  const { ctx, page, log } = await go('ended', 'ended');
  if ((await page.$$('[data-sticker="holo"]')).length !== 1) problems.push('g22: not one holo on a settled ended trip');
  await shot(page, log, 'g22-ended');
  await ctx.close();
}
{
  const { ctx, page, log } = await go('endedOpen', 'ended');
  if ((await page.$$('[data-sticker="holo"]')).length) problems.push('g22 open: a holo on an unsettled trip');
  await want(page, '[data-open-lines]', 'g22 open lines');
  await shot(page, log, 'g22-ended-open');
  await ctx.close();
}
// settle_changed: the list is drawn again from extra.settle, with the band.
{
  const { ctx, page, log } = await go('settleChanged', 'trip');
  await page.click('[data-tab="settle"]');
  await page.click('[data-mark="m4-m1"]');
  await page.click('[data-yes]');
  await want(page, '[data-band]', 'settle_changed band');
  if (!/The list just changed: someone changed a cost or marked a payment/.test(await text(page))) problems.push('settle_changed: no band words');
  await shot(page, log, 'g14-settle-changed');
  await ctx.close();
}
// A zloty trip never shows a euro sign.
{
  const { ctx, page, log } = await go('zloty', 'trip');
  if (/€/.test(await text(page))) problems.push('zloty: a euro sign on a PLN trip');
  await shot(page, log, 'x-zloty');
  await ctx.close();
}
// Reduced motion: the sheet comes in without animating.
{
  const { ctx, page, log } = await go('costs', 'trip', { reduced: true });
  await page.click('[data-tab="settle"]');
  await page.click('[data-mark="m2-m1"]');
  await want(page, '[data-sheet="paid"]', 'reduced: sheet');
  const anim = await page.evaluate(() => [...document.querySelectorAll('.split *')].map((e) => getComputedStyle(e).animationName).filter((a) => a !== 'none'));
  if (anim.length) problems.push(`reduced motion: animates (${[...new Set(anim)].join(' ')})`);
  await check('reduced', page, log, 390);
  await ctx.close();
}

await browser.close();
await fake.close();
fs.writeFileSync(path.join(out, 'split-results.json'), JSON.stringify({ screens: results, problems }, null, 2));
console.log(JSON.stringify(results, null, 1));
if (problems.length) {
  console.error(`\n${problems.length} problem(s):\n  ${problems.join('\n  ')}`);
  process.exit(1);
}
console.log(`\nsplit guest page clean under the pocket CSP; shots in ${out}`);
