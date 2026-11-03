package frame

import (
	"bytes"
	"encoding/json"
	"testing"
)

// 一个 app(client) 发给 device 的 jog.start 请求帧。
// 对齐 spec-1 需求 2 / spec-3 design §1 / spec-2 §4：
// 帧头 source/target/kind/request_id，payload 承载业务 Request，云不解析。
const sampleReqJSON = `{
  "source": {"role": "client", "id": "app-7f3a"},
  "target": {"role": "device", "id": "dev-abc"},
  "kind": "req",
  "request_id": 42,
  "payload": {
    "request_id": 42,
    "method": "device.jog.start",
    "params": {"axis": "x", "direction": 1, "feedrate": 1200}
  }
}`

// 一个 device 推给 app 的 state.report 事件帧：无 request_id、kind=event。
const sampleEventJSON = `{
  "source": {"role": "device", "id": "dev-abc"},
  "target": {"role": "client", "id": "app-7f3a"},
  "kind": "event",
  "payload": {
    "method": "device.state.report",
    "params": {"status": "running", "position": {"x": 10.5}, "progress": 0.3}
  }
}`

// 帧头字段解析正确：source/target/kind/request_id 都读到位。
func TestDecode_Header(t *testing.T) {
	f, err := Decode([]byte(sampleReqJSON))
	if err != nil {
		t.Fatalf("decode failed: %v", err)
	}
	if f.Source.Role != RoleClient || f.Source.Id != "app-7f3a" {
		t.Errorf("source wrong: %+v", f.Source)
	}
	if f.Target.Role != RoleDevice || f.Target.Id != "dev-abc" {
		t.Errorf("target wrong: %+v", f.Target)
	}
	if f.Kind != KindReq {
		t.Errorf("kind = %q, want req", f.Kind)
	}
	if f.RequestId == nil || *f.RequestId != 42 {
		t.Errorf("request_id = %v, want 42", f.RequestId)
	}
	if f.TraceId != nil {
		t.Errorf("trace_id should be nil (MVP 不填), got %v", f.TraceId)
	}
}

// 核心卡点：payload 原样保留为未解析的原始 JSON，云不触碰业务语义（D4）。
// 验证方式：解出的 payload 反序列化后与源 JSON 里的 payload 语义等价，
// 且云代码从未把它拆成具体业务结构体。
func TestDecode_PayloadOpaque(t *testing.T) {
	f, err := Decode([]byte(sampleReqJSON))
	if err != nil {
		t.Fatalf("decode failed: %v", err)
	}
	// payload 是 RawMessage（原始字节），不是被解析的结构体。
	if len(f.Payload) == 0 {
		t.Fatal("payload is empty, want raw bytes preserved")
	}
	// 语义等价校验：把源 payload 和解出的 payload 都 normalize 后比对，
	// 证明内容一字不丢，而云始终没把它解析成业务类型。
	var srcWhole map[string]json.RawMessage
	if err := json.Unmarshal([]byte(sampleReqJSON), &srcWhole); err != nil {
		t.Fatal(err)
	}
	if !jsonSemEqual(t, srcWhole["payload"], f.Payload) {
		t.Errorf("payload not preserved verbatim\n got: %s", f.Payload)
	}
}

// event 帧：无 request_id、kind=event，payload 原样。
func TestDecode_Event(t *testing.T) {
	f, err := Decode([]byte(sampleEventJSON))
	if err != nil {
		t.Fatalf("decode failed: %v", err)
	}
	if f.Kind != KindEvent {
		t.Errorf("kind = %q, want event", f.Kind)
	}
	if f.RequestId != nil {
		t.Errorf("event should have no request_id, got %v", *f.RequestId)
	}
	if len(f.Payload) == 0 {
		t.Error("event payload empty")
	}
}

// 编解码可逆：decode(encode(frame)) 的帧头与 payload 语义不变（spec-1 需求 2.4）。
func TestEncodeDecode_RoundTrip(t *testing.T) {
	orig, err := Decode([]byte(sampleReqJSON))
	if err != nil {
		t.Fatal(err)
	}
	encoded, err := Encode(orig)
	if err != nil {
		t.Fatal(err)
	}
	back, err := Decode(encoded)
	if err != nil {
		t.Fatal(err)
	}
	if back.Source != orig.Source || back.Target != orig.Target || back.Kind != orig.Kind {
		t.Errorf("header changed after round-trip\n orig: %+v\n back: %+v", orig, back)
	}
	if (back.RequestId == nil) != (orig.RequestId == nil) ||
		(back.RequestId != nil && *back.RequestId != *orig.RequestId) {
		t.Errorf("request_id changed: %v -> %v", orig.RequestId, back.RequestId)
	}
	if !jsonSemEqual(t, orig.Payload, back.Payload) {
		t.Errorf("payload changed after round-trip")
	}
}

// 帧头编码时 omitempty 生效：event 帧不应输出 request_id / trace_id 字段。
func TestEncode_OmitEmpty(t *testing.T) {
	f, _ := Decode([]byte(sampleEventJSON))
	out, err := Encode(f)
	if err != nil {
		t.Fatal(err)
	}
	var m map[string]json.RawMessage
	if err := json.Unmarshal(out, &m); err != nil {
		t.Fatal(err)
	}
	if _, ok := m["request_id"]; ok {
		t.Error("event encode should omit request_id")
	}
	if _, ok := m["trace_id"]; ok {
		t.Error("MVP encode should omit trace_id")
	}
}

// jsonSemEqual 比对两段 JSON 的语义是否相等（忽略空白/键序差异）。
func jsonSemEqual(t *testing.T, a, b json.RawMessage) bool {
	t.Helper()
	var na, nb bytes.Buffer
	if err := json.Compact(&na, a); err != nil {
		t.Fatal(err)
	}
	if err := json.Compact(&nb, b); err != nil {
		t.Fatal(err)
	}
	// 用 map 比对消除键序影响。
	var ma, mb any
	if err := json.Unmarshal(na.Bytes(), &ma); err != nil {
		t.Fatal(err)
	}
	if err := json.Unmarshal(nb.Bytes(), &mb); err != nil {
		t.Fatal(err)
	}
	ja, _ := json.Marshal(ma)
	jb, _ := json.Marshal(mb)
	return bytes.Equal(ja, jb)
}
