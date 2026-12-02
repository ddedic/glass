// Nothing is captured while nobody needs pictures: the displays are duplicated when a viewer
// (or an agent) wants them, and let go 10 s after the last one. See README.md.

import { test, expect } from '@playwright/test';
import { desk, hostLog, startHost, tunnel } from './vm.mjs';

test.describe.configure({ mode: 'serial' });

const PORT = Number(process.env.GLASS_VM_PORT ?? 18090);
let token;
let closeTunnel;
let page;

const stops = () => (hostLog().match(/capture stopped: nobody is viewing/g) ?? []).length;
const starts = () => (hostLog().match(/capture started again/g) ?? []).length;

test.beforeAll(async () => {
  token = startHost();
  closeTunnel = await tunnel(PORT);
});

test.afterAll(async () => {
  await page?.context().close();
  closeTunnel?.();
});

test('nothing is captured before anyone watches', async () => {
  await expect.poll(stops, { timeout: 15_000 }).toBe(1);
});

test("an agent's screenshot comes while nothing is captured", async () => {
  const out = desk(
    `$p = New-Object System.Diagnostics.Process
$p.StartInfo.FileName = "$env:LOCALAPPDATA\\Programs\\Glass\\bin\\glass.exe"
$p.StartInfo.Arguments = 'mcp'
$p.StartInfo.UseShellExecute = $false
$p.StartInfo.RedirectStandardInput = $true
$p.StartInfo.RedirectStandardOutput = $true
[void]$p.Start()
$in = New-Object System.IO.StreamWriter($p.StandardInput.BaseStream, (New-Object System.Text.UTF8Encoding $false))
function Ask($m) { $in.WriteLine($m); $in.Flush(); $line = $p.StandardOutput.ReadLine(); 'length ' + $line.Length + ' ' + $line.Substring(0, [Math]::Min(160, $line.Length)) }
Ask '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"vm-test","version":"1"}}}'
$in.WriteLine('{"jsonrpc":"2.0","method":"notifications/initialized"}'); $in.Flush()
Ask '{"jsonrpc":"2.0","id":10,"method":"tools/call","params":{"name":"screenshot","arguments":{}}}'
$p.Kill()`,
    { timeout: 60 },
  );
  // A picture is thousands of characters of base64; a refusal is a short line.
  const length = Number(/length (\d+) \{"jsonrpc":"2.0","id":10/.exec(out)?.[1] ?? 0);
  expect(length, out).toBeGreaterThan(5000);
  expect(starts()).toBe(1);
});

test('a viewer gets its picture, and capture stops again after it leaves', async ({ browser }) => {
  // The screenshot's capture ends by itself (the agent's look lasts a minute at most).
  await expect.poll(stops, { timeout: 90_000 }).toBe(2);
  const context = await browser.newContext();
  page = await context.newPage();
  const opened = Date.now();
  await page.goto(`http://localhost:${PORT}/#t=${token}`);
  await expect.poll(() => page.locator('#screens canvas').first().evaluate((c) => c.width).catch(() => 0), { timeout: 15_000 }).toBeGreaterThan(0);
  console.log(`first picture ${Date.now() - opened} ms after opening the page`);
  expect(starts()).toBe(2);
  await page.waitForTimeout(3000);
  expect(stops(), 'still captured while watched').toBe(2);
  await context.close();
  page = undefined;
  await expect.poll(stops, { timeout: 30_000 }).toBe(3);
});
