// 布局实测：尺寸、字体、是否裁切。截图读图之外的客观核对。
import puppeteer from 'puppeteer-core';

const CHROME = process.env.CHROME_PATH ?? 'C:/Program Files/Google/Chrome/Application/chrome.exe';
const URL = process.env.APP_URL ?? 'http://127.0.0.1:5173/';

const browser = await puppeteer.launch({ executablePath: CHROME, headless: true });

async function measure(width, height) {
  const page = await browser.newPage();
  await page.setViewport({ width, height, deviceScaleFactor: 2 });
  await page.goto(URL, { waitUntil: 'networkidle0' });
  await page.waitForSelector('.row');
  await new Promise((r) => setTimeout(r, 400));

  const data = await page.evaluate(() => {
    const rect = (el) => {
      if (!el) return null;
      const r = el.getBoundingClientRect();
      return { x: Math.round(r.x), y: Math.round(r.y), w: Math.round(r.width), h: Math.round(r.height) };
    };
    const list = document.querySelector('.results__list');
    const rows = [...document.querySelectorAll('.row')];
    const focal = document.querySelector('.focal__num');
    const style = getComputedStyle(focal);
    const p50s = rows.map((r) => r.querySelector('.row__p50').getBoundingClientRect().right);
    const ips = rows.map((r) => r.querySelector('.row__ip').getBoundingClientRect().left);

    return {
      viewport: { w: window.innerWidth, h: window.innerHeight },
      fontFamily: style.fontFamily,
      fontWeight: style.fontWeight,
      interLoaded: document.fonts.check('500 112px "Inter Variable"'),
      focal: rect(focal),
      focalFontSize: style.fontSize,
      cta: rect(document.querySelector('.cta')),
      list: rect(list),
      listClient: list.clientHeight,
      listScroll: list.scrollHeight,
      rows: rows.length,
      rowH: rows[0] ? Math.round(rows[0].getBoundingClientRect().height) : null,
      firstRow: rect(rows[0]),
      lastRow: rect(rows[rows.length - 1]),
      p50RightEdges: [...new Set(p50s.map((v) => Math.round(v)))],
      ipLeftEdges: [...new Set(ips.map((v) => Math.round(v)))],
      overflowX: document.documentElement.scrollWidth > window.innerWidth,
      overflowY: document.documentElement.scrollHeight > window.innerHeight,
    };
  });

  await page.close();
  return data;
}

console.log('1200×760');
console.log(JSON.stringify(await measure(1200, 760), null, 2));
console.log('\n1040×640');
console.log(JSON.stringify(await measure(1040, 640), null, 2));

await browser.close();
