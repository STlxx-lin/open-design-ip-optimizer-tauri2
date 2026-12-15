// 用本机 Chrome 跑 design skill 的页面审计脚本，并导出 1440 / 390 截图。
import puppeteer from 'puppeteer-core';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

const CHROME = process.env.CHROME_PATH ?? 'C:/Program Files/Google/Chrome/Application/chrome.exe';
const SKILL = 'C:/Users/14147/.zcode/cli/plugins/cache/zcode-plugins-official/design/0.8.0/skills/design/scripts/audit-page.js';
const PAGE = resolve('原型/logo.html');
const OUT = resolve('out');

const auditSource = readFileSync(SKILL, 'utf8');
const browser = await puppeteer.launch({ executablePath: CHROME, headless: true });

for (const [width, height] of [[1440, 900], [390, 844]]) {
  const page = await browser.newPage();
  await page.setViewport({ width, height, deviceScaleFactor: 2 });
  await page.goto(pathToFileURL(PAGE).href, { waitUntil: 'networkidle0' });
  await new Promise((r) => setTimeout(r, 300));
  const result = await page.evaluate(auditSource);
  const summarize = (group) =>
    Object.entries(group ?? {}).map(([key, value]) => ({
      key,
      count: value.count,
      sigs: value.sigs,
      samples: value.samples,
    }));
  console.log(JSON.stringify({ width, mustFix: summarize(result.mustFix), advisory: summarize(result.advisory) }, null, 2));
  await page.screenshot({ path: resolve(OUT, `logo-${width}.png`), fullPage: true });
  await page.close();
}

await browser.close();
