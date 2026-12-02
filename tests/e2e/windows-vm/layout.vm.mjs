// A Mac viewer's characters on a Windows computer with another keyboard layout (#146):
// Croatian, where Shift+2 is " and Y and Z swap. What the viewer typed arrives, in an app
// and at the lock screen. Changes the layout and the password for the run, and puts them
// back. See README.md.

import { readFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { test, expect } from '@playwright/test';
import { desk, ps, startHost, tunnel, WORK } from './vm.mjs';

test.describe.configure({ mode: 'serial' });

const PORT = Number(process.env.GLASS_VM_PORT ?? 18092);
let token;
let closeTunnel;
let page;

const US = '0409:00000409';
const CROATIAN = '0409:0000041A';
const layout = (tip) => desk(`$l = Get-WinUserLanguageList; $l[0].InputMethodTips.Clear(); $l[0].InputMethodTips.Add('${tip}'); Set-WinUserLanguageList $l -Force`);

// Keys as a US Mac keyboard presses them, and what they should type.
const KEYS = { '@': 'Shift+Digit2', '"': 'Shift+Quote', y: 'KeyY', z: 'KeyZ', H: 'Shift+KeyH', '-': 'Minus', 7: 'Digit7', q: 'KeyQ', G: 'Shift+KeyG', l: 'KeyL', s: 'KeyS' };
const typeAsKeys = async (text) => {
  for (const c of text) {
    await page.keyboard.press(KEYS[c]);
    await page.waitForTimeout(60);
  }
};
const PASSWORD = 'Gl@ss"yz-7q';
const original = () => readFileSync(`${homedir()}/VMs/win11/credentials.txt`, 'utf8').match(/password\s*[:=]\s*(\S+)/i)[1];
// Not \`net user\`: PowerShell 5.1 passes a " in an argument mangled.
const setPassword = (pw) => ps(`([ADSI]'WinNT://./glass,user').SetPassword([Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('${Buffer.from(pw).toString('base64')}')))`);
const locked = () => /LogonUI/.test(ps('Get-Process LogonUI -EA 0 | Select -Expand Name; exit 0'));

test.beforeAll(async ({ browser }) => {
  layout(CROATIAN);
  token = startHost();
  closeTunnel = await tunnel(PORT);
  const context = await browser.newContext({ permissions: ['clipboard-read', 'clipboard-write'] });
  page = await context.newPage();
  await page.goto(`http://localhost:${PORT}/#t=${token}`);
  await expect.poll(() => page.locator('#screens canvas').first().evaluate((c) => c.width).catch(() => 0), { timeout: 30_000 }).toBeGreaterThan(0);
  await page.waitForTimeout(1500);
});

test.afterAll(async () => {
  setPassword(original());
  layout(US);
  await page?.context().close();
  closeTunnel?.();
});

test('an app gets the characters typed, not what the keys mean in Croatian', async () => {
  const file = `${WORK}\\vm-${Date.now()}.txt`;
  desk(`Get-Process notepad -EA 0 | Stop-Process -Force; Start-Sleep -Milliseconds 300
Remove-Item "$env:LOCALAPPDATA\\Packages\\Microsoft.WindowsNotepad_8wekyb3d8bbwe\\LocalState\\TabState\\*" -EA 0
Set-Content '${file}' '' -NoNewline; Start-Process notepad -ArgumentList '${file}' -WindowStyle Maximized`);
  await page.waitForTimeout(2500);
  const box = await page.locator('#screens canvas').first().boundingBox();
  await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
  await page.waitForTimeout(500);
  await typeAsKeys('H@"yz');
  await page.keyboard.press('Control+KeyA');
  await page.keyboard.press('Control+KeyC');
  await expect.poll(() => desk('Get-Clipboard -Raw').trim(), { timeout: 10_000 }).toBe('H@"yz');
  desk('Get-Process notepad -EA 0 | Stop-Process -Force');
});

test('a password with @ and " unlocks the lock screen', async () => {
  setPassword(PASSWORD);
  desk('rundll32.exe user32.dll,LockWorkStation');
  await expect.poll(locked, { timeout: 15_000 }).toBe(true);
  await page.waitForTimeout(3000);
  // The curtain lifts on a key, and the password box takes the keyboard (and the Space).
  await page.keyboard.press('Space');
  await page.waitForTimeout(2000);
  for (let i = 0; i < 15; i++) await page.keyboard.press('Backspace');
  await typeAsKeys(PASSWORD);
  await page.keyboard.press('Enter');
  await expect.poll(locked, { timeout: 20_000 }).toBe(false);
});
