// 界面自查：渲染 @2x 截图，并真实触发点击 / 拖拽，核对状态是否变化。
// 用法：先 `npm run dev`，再 `npm run shots`。
import puppeteer from 'puppeteer-core';
import { mkdirSync } from 'node:fs';
import { resolve } from 'node:path';

const CHROME = process.env.CHROME_PATH ?? 'C:/Program Files/Google/Chrome/Application/chrome.exe';
const URL = process.env.APP_URL ?? 'http://127.0.0.1:5173/';
const OUT = resolve('out');
mkdirSync(OUT, { recursive: true });

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...args) => console.log('·', ...args);

const browser = await puppeteer.launch({ executablePath: CHROME, headless: true });

async function open(width, height) {
  const page = await browser.newPage();
  await page.setViewport({ width, height, deviceScaleFactor: 2 });
  await page.goto(URL, { waitUntil: 'networkidle0' });
  await page.waitForSelector('.focal__num');
  await sleep(400);
  return page;
}

const read = (page) =>
  page.evaluate(() => ({
    focal: document.querySelector('.focal__num')?.textContent ?? null,
    ip: document.querySelector('.focal__ip')?.textContent ?? null,
    colo: document.querySelector('.focal__colo')?.textContent ?? null,
    cta: document.querySelector('.cta__label')?.textContent ?? null,
    rows: document.querySelectorAll('.row').length,
    selectedRow: document.querySelector('.row--active .row__ip')?.textContent ?? null,
    monitor: document.querySelector('.switch')?.getAttribute('aria-checked') ?? null,
    seg: document.querySelector('.seg__item--on')?.textContent ?? null,
    applyDisabled: document.querySelector('.apply')?.disabled ?? null,
    revertDisabled: document.querySelector('.revert')?.disabled ?? null,
    notice: document.querySelector('.notice')?.textContent ?? null,
    scrollable: (() => {
      const list = document.querySelector('.results__list');
      return list ? list.scrollHeight > list.clientHeight : false;
    })(),
    overflowX: document.documentElement.scrollWidth > window.innerWidth,
    overflowY: document.documentElement.scrollHeight > window.innerHeight,
  }));

const box = (page, selector) =>
  page.$eval(selector, (el) => {
    const r = el.getBoundingClientRect();
    return { x: r.x, y: r.y, width: r.width, height: r.height };
  });

const report = {};

// 1. 默认态 1200×760
{
  const page = await open(1200, 760);
  report.default = await read(page);
  await page.screenshot({ path: resolve(OUT, '01-default-1200.png') });
  log('默认态', JSON.stringify(report.default));

  // 2. 点击「优选」→ 扫描中
  await page.click('.cta');
  await sleep(700);
  report.scanning = await read(page);
  await page.screenshot({ path: resolve(OUT, '02-scanning.png') });
  log('扫描中', JSON.stringify(report.scanning));

  // 3. 扫描结束 → 自动应用最优
  await page.waitForFunction(
    () => document.querySelector('.cta__label')?.textContent === '优选',
    { timeout: 15000 },
  );
  await sleep(700);
  report.done = await read(page);
  await page.screenshot({ path: resolve(OUT, '03-done.png') });
  log('扫描完成', JSON.stringify(report.done));

  // 4. 拖拽分段控件滑块（保持按住）→ 松手切到备线路
  const seg = await box(page, '.seg');
  const thumb = await box(page, '.seg__thumb');
  const startX = thumb.x + thumb.width / 2;
  const y = seg.y + seg.height / 2;
  await page.mouse.move(startX, y);
  await page.mouse.down();
  await page.mouse.move(startX + 60, y, { steps: 8 });
  await sleep(120);
  await page.screenshot({ path: resolve(OUT, '04-seg-dragging.png') });
  report.dragging = await read(page);
  await page.mouse.move(startX + seg.width, y, { steps: 6 });
  await page.mouse.up();
  await sleep(500);
  report.backup = await read(page);
  await page.screenshot({ path: resolve(OUT, '05-line-backup.png') });
  log('拖拽中', JSON.stringify(report.dragging));
  log('切到备线路', JSON.stringify(report.backup));

  // 5. 监控开关：拖拽到开启
  const sw = await box(page, '.switch');
  const sx = sw.x + 10;
  const sy = sw.y + sw.height / 2;
  await page.mouse.move(sx, sy);
  await page.mouse.down();
  await page.mouse.move(sx + 30, sy, { steps: 6 });
  await page.mouse.up();
  await sleep(500);
  report.monitor = await read(page);
  await page.screenshot({ path: resolve(OUT, '06-monitor-on.png') });
  log('监控开启', JSON.stringify(report.monitor));

  // 6. 点结果行 → 只选中，不改变当前线路；「应用」变为可用
  const otherRow = await page.$('.row:not(.row--active)');
  if (otherRow) {
    await otherRow.click();
    await sleep(400);
    report.picked = await read(page);
    await page.screenshot({ path: resolve(OUT, '07-row-selected.png') });
    log('选中结果行', JSON.stringify(report.picked));

    // 7. 点「应用」→ 选中的 IP 落到当前线路
    await page.click('.apply');
    await sleep(500);
    report.applied = await read(page);
    await page.screenshot({ path: resolve(OUT, '08-applied.png') });
    log('点击应用', JSON.stringify(report.applied));
  }

  // 7.5 回滚：pinned 后可用，点击后回滚并禁用
  report.beforeRevert = await read(page);
  if (report.beforeRevert.revertDisabled === false) {
    await page.click('.revert');
    await sleep(600);
    report.reverted = await read(page);
    await page.screenshot({ path: resolve(OUT, '11-reverted.png') });
    log('回滚', JSON.stringify(report.reverted));
  }

  // 8. 按压态：按住「优选」
  const cta = await box(page, '.cta');
  await page.mouse.move(cta.x + cta.width / 2, cta.y + cta.height / 2);
  await page.mouse.down();
  await sleep(200);
  await page.screenshot({ path: resolve(OUT, '09-cta-pressed.png') });
  await page.mouse.up();
  await sleep(200);

  await page.close();
}

// 9. 最小窗口 1040×640
{
  const page = await open(1040, 640);
  report.min = await read(page);
  await page.screenshot({ path: resolve(OUT, '10-min-1040.png') });
  log('最小窗口', JSON.stringify(report.min));
  await page.close();
}

await browser.close();

const checks = {
  '点击优选进入扫描': report.scanning.cta === '取消',
  '扫描完成后选中第一名、应用变为可用': report.done.cta === '优选' && report.done.rows > 0 &&
    report.done.selectedRow !== report.done.ip && report.done.applyDisabled === false,
  '拖拽分段控件切到备线路': report.backup.seg === '备线路' && report.backup.ip !== report.done.ip,
  '拖拽开关开启监控': report.monitor.monitor === 'true',
  '点击结果行只选中、不改当前线路': report.picked
    ? report.picked.ip === report.monitor.ip &&
      report.picked.selectedRow !== report.picked.ip &&
      report.picked.applyDisabled === false
    : false,
  '点击应用把选中 IP 落到当前线路': report.applied
    ? report.applied.ip === report.picked.selectedRow && report.applied.revertDisabled === false
    : false,
  '应用后自动重置网络缓存': report.applied
    ? (report.applied.notice ?? '').includes('重置网络缓存')
    : false,
  '回滚按钮按 pinned 启用并在回滚后复位': report.reverted ? report.reverted.revertDisabled === true : false,
  '无横向/纵向溢出': !report.default.overflowX && !report.default.overflowY && !report.min.overflowX && !report.min.overflowY,
};

console.log('\n交互核对');
for (const [name, ok] of Object.entries(checks)) {
  console.log(`${ok ? '通过' : '未通过'}  ${name}`);
}
console.log('\n截图目录', OUT);
