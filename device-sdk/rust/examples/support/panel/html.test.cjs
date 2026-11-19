// Executes the actual embedded page script against an isolated DOM/network stub.
// No request is ever sent to the live runtime or Cloud.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');
const source = fs.readFileSync(`${__dirname}/html.rs`, 'utf8');
const script = source.split('<script>')[1].split('</script>')[0];
const ids = new Set([...source.matchAll(/id="([^"]+)"/g)].map(match => match[1]));
const elements = new Map([...ids].map(id => [id, {
  dataset: {}, style: {setProperty() {}}, classList: {toggle() {}},
  hidden: true, textContent: '', value: '100', disabled: false,
  open: false, setAttribute() {}, removeAttribute() {}, replaceChildren() {}, append() {}, focus() {},
  showModal() { this.open = true; }, close() { this.open = false; },
}]));
const element = () => ({setAttribute() {}});
const panel = {device_id: 'isolated-test', claim_supported: true,
  registration_state: 'unregistered', claim_state: 'unclaimed', connection_status: 'awaiting_registration'};
let socket, requests = 0, completeRegistration;
let storedAppearance = JSON.stringify({mode: 'light', colors: {light: 'green', dark: 'coral'}});
class FakeSocket {
  static OPEN = 1;
  constructor() { socket = this; this.readyState = 1; }
  send() {}
}
const context = vm.createContext({
  document: {getElementById(id) { assert(ids.has(id), `Missing DOM id ${id}`); return elements.get(id); },
    body: {dataset: {}}, createElement: element, createElementNS: element,
    createTextNode: text => text, querySelectorAll: () => [], addEventListener() {}},
  window: {addEventListener() {}}, localStorage: {getItem(key) { if (key === 'cavo-panel-appearance-v1') return storedAppearance; if (key === 'cavo-panel-theme') return 'dark'; return null; }, setItem(key, value) { if (key === 'cavo-panel-appearance-v1') storedAppearance = value; }},
  matchMedia: () => ({matches: true}), WebSocket: FakeSocket,
  location: {protocol: 'http:', host: 'isolated.invalid'}, setTimeout: () => 0,
  clearTimeout() {}, AbortSignal, URL,
  fetch: async (url, options) => {
    if (url === '/api/state') return {ok: true, json: async () => structuredClone(panel)};
    assert.equal(url, '/api/register'); assert.equal(options.method, 'POST');
    requests++;
    return new Promise(resolve => { completeRegistration = resolve; });
  },
});
const flush = () => new Promise(resolve => setImmediate(resolve));
(async () => {
  vm.runInContext(script, context);
  await flush();
  assert.equal(elements.get('mode').value, 'light', 'valid saved product preference must beat legacy and system mode');
  assert.equal(elements.get('palette').value, 'green');
  const settings = elements.get('appearance-dialog');
  elements.get('open-settings').onclick();
  assert.equal(settings.open, true, 'settings entry must open the in-product appearance dialog');
  elements.get('mode').value = 'dark'; elements.get('mode').onchange();
  assert.equal(elements.get('palette').value, 'coral');
  elements.get('palette').value = 'blue'; elements.get('palette').onchange();
  elements.get('mode').value = 'light'; elements.get('mode').onchange();
  assert.equal(elements.get('palette').value, 'green', 'light theme must retain its own palette');
  const saved = JSON.parse(storedAppearance);
  assert.equal(saved.mode, 'light'); assert.equal(saved.colors.dark, 'blue'); assert.equal(saved.colors.light, 'green');
  assert.match(elements.get('appearance-summary').textContent, /浅色 · 松绿/);
  elements.get('close-settings').onclick(); assert.equal(settings.open, false);
  const button = elements.get('register'), feedback = elements.get('registration-feedback');
  assert.equal(button.disabled, false);
  const pending = button.onclick();
  assert.equal(button.disabled, true);
  assert.match(button.textContent, /正在注册/);
  assert.equal(feedback.hidden, false);
  socket.onmessage({data: JSON.stringify({type: 'panel', panel})});
  assert.equal(button.disabled, true, 'WS render must not unlock an in-flight registration');
  await button.onclick();
  assert.equal(requests, 1, 'duplicate click must not resend');
  completeRegistration({ok: false, status: 400, json: async () => ({error: 'invalid_argument'})});
  await pending;
  assert.equal(button.disabled, false);
  assert.match(feedback.textContent, /设备注册失败：invalid_argument/);
  socket.onmessage({data: JSON.stringify({type: 'state', seq: 99})});
  assert.match(feedback.textContent, /设备注册失败：invalid_argument/, 'WS status must not erase registration error');
  console.log('PASS: appearance settings, preference precedence, registration request and persistent error');
})().catch(error => { console.error(error); process.exitCode = 1; });
