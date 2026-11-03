pub const PAGE: &str = r####"<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>iot-kit Virtual Console</title>
  <style>
    :root {
      color-scheme: light;
      --bg: #eef1f3;
      --paper: #ffffff;
      --ink: #17202b;
      --muted: #647180;
      --line: #d7dde3;
      --accent: #c95b2c;
      --accent-dark: #9c3f1b;
      --green: #16745c;
      --red: #b42318;
      --blue: #2457a6;
      --terminal: #111820;
      --terminal-line: #2b3642;
    }

    * { box-sizing: border-box; }
    body {
      margin: 0;
      background: var(--bg);
      color: var(--ink);
      font-family: Inter, ui-sans-serif, system-ui, -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif;
      font-size: 14px;
      line-height: 1.45;
    }
    button, pre { font: inherit; }
    .topbar {
      min-height: 64px;
      padding: 0 28px;
      background: var(--paper);
      border-bottom: 1px solid var(--line);
      display: flex;
      align-items: center;
      justify-content: space-between;
      gap: 20px;
    }
    .brand {
      display: flex;
      align-items: baseline;
      gap: 10px;
      min-width: 0;
    }
    .brand strong { font-size: 17px; letter-spacing: 0; }
    .brand span { color: var(--muted); }
    .runtime {
      display: flex;
      align-items: center;
      gap: 8px;
      flex-wrap: wrap;
      justify-content: flex-end;
    }
    .badge {
      min-width: 92px;
      padding: 5px 9px;
      border: 1px solid var(--line);
      border-radius: 999px;
      background: #f7f8f9;
      color: var(--muted);
      text-align: center;
      font-size: 12px;
      font-weight: 650;
      text-transform: uppercase;
    }
    .badge[data-state="connected"],
    .badge[data-state="live"] {
      border-color: #a8d5c7;
      background: #edf8f4;
      color: var(--green);
    }
    .badge[data-state="error"],
    .badge[data-state="reconnecting"] {
      border-color: #efb4ae;
      background: #fff1ef;
      color: var(--red);
    }
    .shell {
      max-width: 1480px;
      margin: 0 auto;
      padding: 22px 28px 36px;
    }
    .summary {
      display: grid;
      grid-template-columns: repeat(4, minmax(0, 1fr));
      background: var(--paper);
      border: 1px solid var(--line);
      border-radius: 8px;
      margin-bottom: 18px;
      overflow: hidden;
    }
    .summary-item {
      min-width: 0;
      padding: 13px 16px;
      border-right: 1px solid var(--line);
    }
    .summary-item:last-child { border-right: 0; }
    .label {
      display: block;
      color: var(--muted);
      font-size: 11px;
      font-weight: 700;
      text-transform: uppercase;
    }
    .summary-value {
      display: block;
      margin-top: 3px;
      overflow: hidden;
      text-overflow: ellipsis;
      white-space: nowrap;
      font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
      font-size: 13px;
    }
    .layout {
      display: grid;
      grid-template-columns: minmax(340px, 430px) minmax(0, 1fr);
      gap: 18px;
      align-items: start;
    }
    .column { display: grid; gap: 18px; min-width: 0; }
    .panel {
      background: var(--paper);
      border: 1px solid var(--line);
      border-radius: 8px;
      overflow: hidden;
    }
    .panel-head {
      min-height: 45px;
      padding: 11px 14px;
      border-bottom: 1px solid var(--line);
      display: flex;
      align-items: center;
      justify-content: space-between;
      gap: 12px;
    }
    .panel-head h2 {
      margin: 0;
      font-size: 13px;
      text-transform: uppercase;
      letter-spacing: .04em;
    }
    .panel-meta { color: var(--muted); font-size: 12px; }
    .state-grid {
      display: grid;
      grid-template-columns: repeat(2, minmax(0, 1fr));
    }
    .state-cell {
      min-width: 0;
      padding: 13px 14px;
      border-right: 1px solid var(--line);
      border-bottom: 1px solid var(--line);
    }
    .state-cell:nth-child(2n) { border-right: 0; }
    .state-cell:nth-last-child(-n+2) { border-bottom: 0; }
    .state-value {
      display: block;
      margin-top: 3px;
      overflow-wrap: anywhere;
      font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
      font-size: 15px;
      font-weight: 650;
    }
    .coords {
      grid-column: 1 / -1;
      border-right: 0;
    }
    .axis-row {
      display: grid;
      grid-template-columns: repeat(3, minmax(0, 1fr));
      gap: 10px;
      margin-top: 6px;
    }
    .axis {
      padding: 8px;
      background: #f5f7f8;
      border: 1px solid var(--line);
      border-radius: 6px;
      font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
      text-align: center;
      font-weight: 700;
    }
    .controls { padding: 14px; display: grid; gap: 15px; }
    .control-group {
      margin: 0;
      padding: 0;
      border: 0;
    }
    .control-group legend {
      margin-bottom: 7px;
      padding: 0;
      color: var(--muted);
      font-size: 11px;
      font-weight: 700;
      text-transform: uppercase;
    }
    .button-row {
      display: flex;
      flex-wrap: wrap;
      gap: 8px;
    }
    button {
      min-height: 36px;
      padding: 7px 12px;
      border: 1px solid #c9d0d7;
      border-radius: 6px;
      background: #fff;
      color: var(--ink);
      cursor: pointer;
      font-size: 12px;
      font-weight: 750;
      text-transform: uppercase;
    }
    button:hover:not(:disabled) { border-color: #929da8; background: #f7f8f9; }
    button:focus-visible { outline: 3px solid #e3a487; outline-offset: 2px; }
    button.primary {
      border-color: var(--accent);
      background: var(--accent);
      color: #fff;
    }
    button.primary:hover:not(:disabled) {
      border-color: var(--accent-dark);
      background: var(--accent-dark);
    }
    button:disabled { cursor: not-allowed; opacity: .42; }
    .command-line {
      min-height: 36px;
      padding: 8px 14px;
      border-top: 1px solid var(--line);
      color: var(--muted);
      font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
      font-size: 12px;
    }
    .raw-grid {
      display: grid;
      grid-template-columns: 1fr;
    }
    .raw-block {
      min-width: 0;
      padding: 12px 14px;
      border-bottom: 1px solid var(--line);
    }
    .raw-block:last-child { border-bottom: 0; }
    pre {
      margin: 7px 0 0;
      min-height: 48px;
      max-height: 190px;
      overflow: auto;
      white-space: pre-wrap;
      overflow-wrap: anywhere;
      color: #263442;
      font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
      font-size: 12px;
    }
    .log-panel { min-height: 640px; }
    .log {
      height: 594px;
      overflow: auto;
      background: var(--terminal);
      color: #d9e0e7;
      font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
      font-size: 12px;
    }
    .log-empty {
      padding: 24px;
      color: #8492a0;
      text-align: center;
    }
    .log-row {
      display: grid;
      grid-template-columns: 82px 112px 68px minmax(0, 1fr);
      gap: 10px;
      padding: 9px 12px;
      border-bottom: 1px solid var(--terminal-line);
      align-items: start;
    }
    .log-time { color: #8795a3; }
    .log-direction { text-transform: uppercase; font-weight: 750; }
    .dir-app_to_device { color: #7fc8ff; }
    .dir-device_to_app { color: #6fd5a1; }
    .dir-system { color: #edc275; }
    .dir-error, .log-level-error { color: #ff8178; }
    .log-body { min-width: 0; overflow-wrap: anywhere; }
    .log-meta { color: #aab5bf; }
    .log-message { color: #eef3f6; }
    @media (max-width: 980px) {
      .layout { grid-template-columns: 1fr; }
      .log-panel { min-height: 0; }
      .log { height: 480px; }
    }
    @media (max-width: 680px) {
      .topbar { padding: 14px 16px; align-items: flex-start; }
      .runtime { justify-content: flex-start; }
      .shell { padding: 16px; }
      .summary { grid-template-columns: repeat(2, minmax(0, 1fr)); }
      .summary-item:nth-child(2) { border-right: 0; }
      .summary-item:nth-child(-n+2) { border-bottom: 1px solid var(--line); }
      .log-row {
        grid-template-columns: 72px minmax(0, 1fr);
        gap: 4px 8px;
      }
      .log-direction { grid-column: 2; }
      .log-body { grid-column: 1 / -1; }
    }
  </style>
</head>
<body>
  <header class="topbar">
    <div class="brand">
      <strong>iot-kit</strong>
      <span>Virtual Console</span>
    </div>
    <div class="runtime">
      <span id="connectionBadge" class="badge" data-state="connecting">connecting</span>
      <span id="sseBadge" class="badge" data-state="connecting">SSE connecting</span>
    </div>
  </header>

  <main class="shell">
    <section class="summary" aria-label="Runtime identity">
      <div class="summary-item">
        <span class="label">App</span>
        <span id="appId" class="summary-value">-</span>
      </div>
      <div class="summary-item">
        <span class="label">Device</span>
        <span id="deviceId" class="summary-value">-</span>
      </div>
      <div class="summary-item">
        <span class="label">Broker</span>
        <span id="broker" class="summary-value">-</span>
      </div>
      <div class="summary-item">
        <span class="label">Last request</span>
        <span id="lastRequest" class="summary-value">none</span>
      </div>
    </section>

    <div class="layout">
      <div class="column">
        <section class="panel" aria-labelledby="machineTitle">
          <div class="panel-head">
            <h2 id="machineTitle">Machine</h2>
            <span class="panel-meta">VirtualIo</span>
          </div>
          <div class="state-grid">
            <div class="state-cell">
              <span class="label">Job</span>
              <span id="jobPhase" class="state-value">-</span>
            </div>
            <div class="state-cell">
              <span class="label">Machine state</span>
              <span id="machineState" class="state-value">-</span>
            </div>
            <div class="state-cell">
              <span class="label">Fan</span>
              <span id="fanSpeed" class="state-value">-</span>
            </div>
            <div class="state-cell">
              <span class="label">Light</span>
              <span id="lightState" class="state-value">-</span>
            </div>
            <div class="state-cell">
              <span class="label">E-stop</span>
              <span id="estopState" class="state-value">-</span>
            </div>
            <div class="state-cell">
              <span class="label">Position</span>
              <div class="axis-row">
                <div class="axis"><span class="label">X</span><span id="axisX">0.000</span></div>
                <div class="axis"><span class="label">Y</span><span id="axisY">0.000</span></div>
                <div class="axis"><span class="label">Z</span><span id="axisZ">0.000</span></div>
              </div>
            </div>
          </div>
        </section>

        <section class="panel" aria-labelledby="commandsTitle">
          <div class="panel-head">
            <h2 id="commandsTitle">Commands</h2>
            <span class="panel-meta">method + params</span>
          </div>
          <div class="controls">
            <fieldset class="control-group">
              <legend>JOG</legend>
              <div class="button-row">
                <button type="button" data-action="jog">Jog</button>
                <button type="button" data-action="stop">Stop</button>
              </div>
            </fieldset>
            <fieldset class="control-group">
              <legend>JOB</legend>
              <div class="button-row">
                <button type="button" data-action="download">Download</button>
                <button type="button" data-action="load">Load</button>
                <button type="button" class="primary" data-action="start">Start</button>
              </div>
            </fieldset>
            <fieldset class="control-group">
              <legend>DEVICE</legend>
              <div class="button-row">
                <button type="button" data-action="get_status">Get status</button>
              </div>
            </fieldset>
          </div>
          <div id="commandLine" class="command-line" aria-live="polite">idle</div>
        </section>

        <section class="panel" aria-labelledby="rawTitle">
          <div class="panel-head">
            <h2 id="rawTitle">Last result</h2>
            <span id="eventCount" class="panel-meta">0 events</span>
          </div>
          <div class="raw-grid">
            <div class="raw-block">
              <span class="label">Response</span>
              <pre id="rawResponse">none</pre>
            </div>
            <div class="raw-block">
              <span class="label">Error</span>
              <pre id="rawError">none</pre>
            </div>
          </div>
        </section>
      </div>

      <section class="panel log-panel" aria-labelledby="logTitle">
        <div class="panel-head">
          <h2 id="logTitle">Link log</h2>
          <span id="logCount" class="panel-meta">0 entries</span>
        </div>
        <div id="log" class="log" role="log" aria-live="polite">
          <div id="logEmpty" class="log-empty">waiting for events</div>
        </div>
      </section>
    </div>
  </main>

  <script>
    (function () {
      "use strict";

      var state = null;
      var busy = false;
      var logStore = new Map();
      var stateTimer = null;

      function byId(id) {
        return document.getElementById(id);
      }

      function setBadge(id, value, text) {
        var element = byId(id);
        element.dataset.state = value;
        element.textContent = text || value;
      }

      function setText(id, value) {
        byId(id).textContent = value === null || value === undefined || value === "" ? "-" : String(value);
      }

      function responseError(response) {
        if (!response) return null;
        if (response.err) {
          return response.err.message || JSON.stringify(response.err);
        }
        return null;
      }

      function renderDevice(device) {
        setText("jobPhase", device.job_phase || "empty");
        setText("machineState", device.machine_state);
        setText("fanSpeed", Number(device.fan_speed).toString());
        setText("lightState", device.light_on ? "on" : "off");
        setText("estopState", device.estopped ? "active" : "clear");
        setText("axisX", Number(device.x).toFixed(3));
        setText("axisY", Number(device.y).toFixed(3));
        setText("axisZ", Number(device.z).toFixed(3));
      }

      function updateControls() {
        var device = state && state.device ? state.device : {};
        var phase = device.job_phase || "empty";
        var activeJob = phase === "running" || phase === "paused";
        document.querySelectorAll("[data-action]").forEach(function (button) {
          var action = button.dataset.action;
          var unavailable = false;
          if (action === "download") unavailable = activeJob;
          if (action === "load") unavailable = phase !== "downloaded";
          if (action === "start") unavailable = phase !== "loaded";
          if (action === "jog") unavailable = activeJob || device.estopped;
          button.disabled = busy || unavailable;
        });
      }

      function renderState(next) {
        state = next;
        setBadge("connectionBadge", next.connection_status, next.connection_status);
        setText("appId", next.app_id);
        setText("deviceId", next.device_id);
        setText("broker", next.broker);
        setText("lastRequest", next.last_request_id ? ("#" + next.last_request_id + " " + (next.last_method || "")) : "none");
        renderDevice(next.device || {});
        byId("rawResponse").textContent = next.last_response
          ? JSON.stringify(next.last_response, null, 2)
          : "none";
        byId("rawError").textContent = next.last_error || "none";
        if (Array.isArray(next.recent_events)) {
          next.recent_events.forEach(addLog);
        }
        updateControls();
      }

      async function refreshState() {
        if (stateTimer) {
          clearTimeout(stateTimer);
          stateTimer = null;
        }
        try {
          var response = await fetch("/api/state", { cache: "no-store" });
          if (!response.ok) throw new Error("state HTTP " + response.status);
          renderState(await response.json());
        } catch (error) {
          setBadge("connectionBadge", "error", "state offline");
          byId("rawError").textContent = String(error);
        } finally {
          stateTimer = setTimeout(refreshState, 1000);
        }
      }

      function addLog(event) {
        if (!event || typeof event.seq !== "number") return;
        if (logStore.has(event.seq)) return;
        logStore.set(event.seq, event);
        if (logStore.size > 200) {
          var oldest = Math.min.apply(null, Array.from(logStore.keys()));
          logStore.delete(oldest);
        }
        renderLog();
      }

      function renderLog() {
        var events = Array.from(logStore.values()).sort(function (left, right) {
          return left.seq - right.seq;
        }).slice(-100);
        var log = byId("log");
        log.replaceChildren();
        if (events.length === 0) {
          var empty = document.createElement("div");
          empty.className = "log-empty";
          empty.textContent = "waiting for events";
          log.appendChild(empty);
          byId("logCount").textContent = "0 entries";
          return;
        }

        events.forEach(function (event) {
          var row = document.createElement("div");
          row.className = "log-row";

          var time = document.createElement("span");
          time.className = "log-time";
          time.textContent = new Date(event.timestamp_ms).toLocaleTimeString();

          var direction = document.createElement("span");
          direction.className = "log-direction dir-" + safeDirection(event.direction);
          direction.textContent = event.direction;

          var level = document.createElement("span");
          level.className = "log-meta log-level-" + safeDirection(event.level);
          level.textContent = event.level;

          var body = document.createElement("span");
          body.className = "log-body";
          var meta = document.createElement("span");
          meta.className = "log-meta";
          var identifiers = [];
          if (event.request_id !== null && event.request_id !== undefined) {
            identifiers.push("#" + event.request_id);
          }
          if (event.method) identifiers.push(event.method);
          meta.textContent = identifiers.length ? identifiers.join(" / ") + "  " : "";
          var message = document.createElement("span");
          message.className = "log-message";
          message.textContent = event.summary;
          body.append(meta, message);

          row.append(time, direction, level, body);
          log.appendChild(row);
        });
        byId("logCount").textContent = events.length + " entries";
        log.scrollTop = log.scrollHeight;
      }

      function safeDirection(value) {
        return String(value || "unknown").replace(/[^a-z0-9_]/gi, "_");
      }

      function commandLine(text) {
        byId("commandLine").textContent = text;
      }

      async function execute(action) {
        if (busy) return;
        busy = true;
        updateControls();
        commandLine("running " + action);
        try {
          var response = await fetch("/api/command", {
            method: "POST",
            headers: { "content-type": "application/json" },
            body: JSON.stringify({ action: action })
          });
          var payload = await response.json().catch(function () {
            return { ok: false, error: "invalid server response" };
          });
          var protocolError = responseError(payload.response);
          byId("rawResponse").textContent = payload.response
            ? JSON.stringify(payload.response, null, 2)
            : "none";
          byId("rawError").textContent = payload.error || protocolError || "none";
          byId("eventCount").textContent = (payload.event_count || 0) + " events";
          commandLine(
            action + " / HTTP " + response.status +
            " / request " + (payload.request_id ? "#" + payload.request_id : "unknown") +
            " / " + (payload.ok ? "ok" : "error")
          );
        } catch (error) {
          byId("rawResponse").textContent = "none";
          byId("rawError").textContent = String(error);
          byId("eventCount").textContent = "0 events";
          commandLine(action + " / transport error");
        } finally {
          busy = false;
          await refreshState();
        }
      }

      function connectEvents() {
        var events = new EventSource("/api/events");
        events.onopen = function () {
          setBadge("sseBadge", "live", "SSE live");
          refreshState();
        };
        events.addEventListener("log", function (message) {
          try {
            addLog(JSON.parse(message.data));
          } catch (_) {
            commandLine("invalid SSE event");
          }
        });
        events.onerror = function () {
          setBadge("sseBadge", "reconnecting", "SSE reconnecting");
        };
      }

      document.querySelectorAll("[data-action]").forEach(function (button) {
        button.addEventListener("click", function () {
          execute(button.dataset.action);
        });
      });

      refreshState();
      connectEvents();
    }());
  </script>
</body>
</html>
"####;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_is_self_contained_and_exposes_required_actions() {
        for endpoint in ["/api/state", "/api/command", "/api/events"] {
            assert!(PAGE.contains(endpoint), "{endpoint}");
        }
        for action in ["jog", "stop", "download", "load", "start", "get_status"] {
            assert!(
                PAGE.contains(&format!(r#"data-action="{action}""#)),
                "{action}"
            );
        }
        for external in [
            "http://",
            "https://",
            "<script src=",
            "<link rel=\"stylesheet\"",
        ] {
            assert!(!PAGE.contains(external), "{external}");
        }
    }
}
