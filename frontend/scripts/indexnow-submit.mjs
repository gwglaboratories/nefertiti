#!/usr/bin/env node
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const publicDir = path.resolve(__dirname, '../public');

const HOST = 'www.nefertitiai.com';
const INDEXNOW_KEY = '137cc472b5d483e482a3912e2f47b8bc';
const KEY_LOCATION = `https://${HOST}/${INDEXNOW_KEY}.txt`;
const ENDPOINT = 'https://api.indexnow.org/indexnow';

const sitemapPath = path.join(publicDir, 'sitemap.xml');
const sitemapXml = fs.readFileSync(sitemapPath, 'utf8');
const urlList = [...sitemapXml.matchAll(/<loc>(https?:\/\/[^<]+)<\/loc>/g)].map((m) => m[1].trim());

if (urlList.length === 0) {
  console.error('No <loc> URLs found in sitemap.xml');
  process.exit(1);
}

// 1. Verify key file is publicly reachable first
const keyCheck = await fetch(KEY_LOCATION);
const keyBody = (await keyCheck.text()).trim();
if (!keyCheck.ok || keyBody !== INDEXNOW_KEY) {
  console.error(`Key verification failed at ${KEY_LOCATION}: HTTP ${keyCheck.status} (body="${keyBody}")`);
  process.exit(1);
}
console.log(`Verified IndexNow key file at ${KEY_LOCATION}`);

// 2. Submit all sitemap URLs to IndexNow (notifies Bing, Yandex, Seznam, Naver, etc.)
const payload = {
  host: HOST,
  key: INDEXNOW_KEY,
  keyLocation: KEY_LOCATION,
  urlList,
};

const res = await fetch(ENDPOINT, {
  method: 'POST',
  headers: { 'Content-Type': 'application/json; charset=utf-8' },
  body: JSON.stringify(payload),
});

const text = await res.text();
console.log(`IndexNow response: HTTP ${res.status}${text ? ` — ${text}` : ''}`);
console.log(`Submitted ${urlList.length} URLs:`);
for (const u of urlList) console.log(`  - ${u}`);

if (!res.ok) {
  process.exit(1);
}
