// Puts a server list in the Tauri version's localStorage through WebView2's
// debugging port, as if the user had made it. Used by windows_smoke.ps1.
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
let page
for (let i = 0; i < 40 && !page; i++) {
  const list = await fetch('http://127.0.0.1:9222/json').then((r) => r.json()).catch(() => [])
  page = list.find((p) => p.type === 'page' && p.url.includes('tauri.localhost'))
  if (!page) await pause(1000)
}
if (!page) throw new Error('the old version never opened its page')
console.log('old version at', page.url)
const ws = new WebSocket(page.webSocketDebuggerUrl)
await new Promise((ok, no) => { ws.onopen = ok; ws.onerror = no })
const expression = `localStorage.setItem('yaqs:v1', ${JSON.stringify(JSON.stringify(state))}); localStorage.getItem('yaqs:v1').length`
const answer = new Promise((ok) => { ws.onmessage = (m) => ok(m.data) })
ws.send(JSON.stringify({ id: 1, method: 'Runtime.evaluate', params: { expression } }))
console.log(await answer)
await pause(8000) // Chromium writes localStorage to disk a few seconds later
ws.close()
