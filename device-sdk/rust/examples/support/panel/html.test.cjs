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
  setAttribute() {}, removeAttribute() {}, replaceChildren() {}, append() {}, focus() {},
}]));
const element = () => ({setAttribute() {}});
const panel = {device_id: 'isolated-test', claim_supported: true,
  registration_state: 'unregistered', claim_state: 'unclaimed', connection_status: 'awaiting_registration'};
let socket, requests = 0, completeRegistration;
class FakeSocket {
  static OPEN = 1;
  constructor() { socket = this; this.readyState = 1; }
  send() {}
}
const context = vm.createContext({
  document: {getElementById(id) { assert(ids.has(id), `Missing DOM id ${id}`); return elements.get(id); },
    body: {dataset: {}}, createElement: element, createElementNS: element,
    createTextNode: text => text, querySelectorAll: () => [], addEventListener() {}},
  window: {addEventListener() {}}, localStorage: {getItem: () => null},
  matchMedia: () => ({matches: false}), WebSocket: FakeSocket,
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
  console.log('PASS: page startup, click, pending lock, single request, persistent HTTP error');
})().catch(error => { console.error(error); process.exitCode = 1; });
