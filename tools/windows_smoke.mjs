// Puts a server list in the Tauri version's storage, as if the user had made it.
// The old app's webview can't be scripted, but Edge is the same engine: opened
// on the webview's own profile, at the address the app has inside it, it writes
// the same localStorage. Used by windows_smoke.ps1.
// Usage: node windows_smoke.mjs <EBWebView folder>
import { createServer } from 'node:http'
import { spawn } from 'node:child_process'
import { existsSync } from 'node:fs'

const state = {
  version: 3,
  servers: [
    { addr: '127.0.0.1:27015', alias: 'Ñandú', category: 'c1', tags: ['mix'], addedAt: 1 },
    { addr: '127.0.0.1:27016', category: null, tags: [], addedAt: 1 },
  ],
  categories: [{ id: 'c1', name: 'Smoke', color: '#4db8ff' }],
  tags: [{ name: 'mix', color: '#5ec4c4' }],
  buddies: ['shiobi'], alerts: [], savedSearches: [],
  settings: { lang: 'en', density: 'comfortable' }, view: { kind: 'all' }, wall: false,
}
const pause = (ms) => new Promise((r) => setTimeout(r, ms))
let saved
const done = new Promise((ok) => { saved = ok })
const page = `<script>
  localStorage.setItem('yaqs:v1', ${JSON.stringify(JSON.stringify(state))})
  fetch('/saved?' + location.origin + ':' + localStorage.getItem('yaqs:v1').length)
</script>`
const server = createServer((req, res) => {
  if (req.url.startsWith('/saved')) saved(req.url)
  res.setHeader('content-type', 'text/html; charset=utf-8')
  res.end(req.url === '/' ? page : '')
})
await new Promise((ok, no) => server.on('error', no).listen(8099, '127.0.0.1', ok))
const edge = ['C:/Program Files (x86)', 'C:/Program Files'].map((d) => `${d}/Microsoft/Edge/Application/msedge.exe`).find(existsSync)
const browser = spawn(edge, [`--user-data-dir=${process.argv[2]}`, '--headless=new', '--no-first-run',
  '--host-resolver-rules=MAP tauri.localhost:80 127.0.0.1:8099', '--remote-debugging-port=9222', 'http://tauri.localhost/'], { stdio: 'inherit' })
const got = await Promise.race([done, pause(45000)])
if (!got) { browser.kill(); throw new Error('Edge never opened the page') }
console.log('list written:', got)
await pause(8000) // Chromium writes localStorage to disk a few seconds later
// Close it properly, so everything is on disk.
const { webSocketDebuggerUrl } = await (await fetch('http://127.0.0.1:9222/json/version')).json()
const ws = new WebSocket(webSocketDebuggerUrl)
ws.onopen = () => ws.send(JSON.stringify({ id: 1, method: 'Browser.close' }))
await Promise.race([new Promise((ok) => browser.on('exit', ok)), pause(15000)])
process.exit(0)
