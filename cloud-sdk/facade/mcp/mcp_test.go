package mcpfacade

import (
	"context"
	"errors"
	"net/http"
	"net/http/httptest"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/iot-kit/sdk/cloud-sdk/binding"
	"github.com/iot-kit/sdk/cloud-sdk/core"
	"github.com/iot-kit/sdk/cloud-sdk/identity"
	mcp "github.com/modelcontextprotocol/go-sdk/mcp"
)

// serviceFake records Cloud_Core calls and the raw bytes seen by the relay so
// the MCP facade's delegation and non-reencoding guarantees can be asserted.
type serviceFake struct {
	calls     []string
	lastOwner string
	lastRaw   []byte
	err       error
}

func (f *serviceFake) record(name, owner string) {
	f.calls = append(f.calls, name)
	f.lastOwner = owner
}

func (f *serviceFake) RegisterDevice(_ context.Context, owner, _ string) (binding.Device, error) {
	f.record("RegisterDevice", owner)
	return binding.Device{ID: "dev-a", Status: binding.StatusActive}, f.err
}
func (f *serviceFake) GetDevice(_ context.Context, owner, _ string) (binding.Device, error) {
	f.record("GetDevice", owner)
	return binding.Device{ID: "dev-a"}, f.err
}
func (f *serviceFake) ListDevices(_ context.Context, owner string) ([]binding.Device, error) {
	f.record("ListDevices", owner)
	return []binding.Device{}, f.err
}
func (f *serviceFake) RegisterApp(_ context.Context, owner, _ string) (binding.App, error) {
	f.record("RegisterApp", owner)
	return binding.App{ID: "app-a", Status: binding.StatusActive}, f.err
}
func (f *serviceFake) GetApp(_ context.Context, owner, _ string) (binding.App, error) {
	f.record("GetApp", owner)
	return binding.App{ID: "app-a"}, f.err
}
func (f *serviceFake) ListApps(_ context.Context, owner string) ([]binding.App, error) {
	f.record("ListApps", owner)
	return []binding.App{}, f.err
}
func (f *serviceFake) PutGrant(_ context.Context, owner string, _ binding.Grant) (binding.Grant, error) {
	f.record("PutGrant", owner)
	return binding.Grant{AppID: "app-a", DeviceID: "dev-a"}, f.err
}
func (f *serviceFake) GetGrant(_ context.Context, owner, _, _ string) (binding.Grant, error) {
	f.record("GetGrant", owner)
	return binding.Grant{}, f.err
}
func (f *serviceFake) RevokeGrant(_ context.Context, owner, _, _ string) error {
	f.record("RevokeGrant", owner)
	return f.err
}
func (f *serviceFake) HandleMQTTIngress(_ context.Context, _ string, _ []byte) error {
	f.record("HandleMQTTIngress", "")
	return f.err
}
func (f *serviceFake) RelayAsApp(_ context.Context, owner, _ string, raw []byte) error {
	f.record("RelayAsApp", owner)
	f.lastRaw = raw
	return f.err
}
func (f *serviceFake) PresignUpload(_ context.Context, owner, _ string, _ time.Duration) (core.PresignedUpload, error) {
	f.record("PresignUpload", owner)
	return core.PresignedUpload{Method: "PUT"}, f.err
}
func (f *serviceFake) PresignDownload(_ context.Context, owner, _ string, _ time.Duration) (core.PresignedDownload, error) {
	f.record("PresignDownload", owner)
	return core.PresignedDownload{Method: "GET"}, f.err
}

var _ core.Service = (*serviceFake)(nil)

// relayRepositoryFake only overrides the two repository reads used by the
// shared relay. The embedded interface keeps the other methods out of this
// narrow integration test.
type relayRepositoryFake struct {
	binding.Repository
	apps       map[string]binding.App
	allowRelay bool
}

func (f *relayRepositoryFake) GetApp(_ context.Context, owner, appID string) (binding.App, error) {
	app, ok := f.apps[owner+"\x00"+appID]
	if !ok {
		return binding.App{}, binding.ErrNotFound
	}
	return app, nil
}

func (f *relayRepositoryFake) AuthorizeRelay(_ context.Context, source, target binding.Principal) error {
	if !f.allowRelay {
		return binding.ErrForbidden
	}
	if source.Kind == target.Kind ||
		source.Kind != binding.ResourceApp && source.Kind != binding.ResourceDevice ||
		target.Kind != binding.ResourceApp && target.Kind != binding.ResourceDevice {
		return binding.ErrForbidden
	}
	return nil
}

type relayChannelFake struct {
	mu       sync.Mutex
	topic    string
	payloads [][]byte
}

func (c *relayChannelFake) Publish(topic string, payload []byte) error {
	c.mu.Lock()
	defer c.mu.Unlock()
	c.topic = topic
	c.payloads = append(c.payloads, append([]byte(nil), payload...))
	return nil
}

func (*relayChannelFake) Subscribe(string, func(string, []byte)) error { return nil }
func (*relayChannelFake) Close() error                                 { return nil }

func (c *relayChannelFake) snapshot() (string, [][]byte) {
	c.mu.Lock()
	defer c.mu.Unlock()
	return c.topic, append([][]byte(nil), c.payloads...)
}

// ownerRoundTripper injects the trusted owner header into every MCP request so
// the facade's shared authenticator sees the same context HTTP would.
type ownerRoundTripper struct {
	base  http.RoundTripper
	owner string
}

func (rt ownerRoundTripper) RoundTrip(req *http.Request) (*http.Response, error) {
	if rt.owner != "" {
		req.Header.Set(identity.OwnerHeader, rt.owner)
	}
	return rt.base.RoundTrip(req)
}

func connect(t *testing.T, svc core.Service, owner string) *mcp.ClientSession {
	t.Helper()
	server := httptest.NewServer(New(svc, identity.TrustedHeaderAuthenticator{}))
	t.Cleanup(server.Close)

	client := mcp.NewClient(&mcp.Implementation{Name: "test", Version: "0"}, nil)
	transport := &mcp.StreamableClientTransport{
		Endpoint:             server.URL,
		HTTPClient:           &http.Client{Transport: ownerRoundTripper{base: http.DefaultTransport, owner: owner}},
		DisableStandaloneSSE: true,
	}
	session, err := client.Connect(t.Context(), transport, nil)
	if err != nil {
		t.Fatalf("connect MCP: %v", err)
	}
	t.Cleanup(func() { _ = session.Close() })
	return session
}

func TestMCPListsAllTwelveTools(t *testing.T) {
	session := connect(t, &serviceFake{}, "owner-a")
	result, err := session.ListTools(t.Context(), nil)
	if err != nil {
		t.Fatal(err)
	}
	want := map[string]bool{
		"register_device": true, "get_device": true, "list_devices": true,
		"register_app": true, "get_app": true, "list_apps": true,
		"put_grant": true, "get_grant": true, "revoke_grant": true,
		"presign_upload": true, "presign_download": true, "send_frame": true,
	}
	got := map[string]bool{}
	for _, tool := range result.Tools {
		got[tool.Name] = true
	}
	if len(got) != len(want) {
		t.Fatalf("tool count = %d, want %d (%v)", len(got), len(want), got)
	}
	for name := range want {
		if !got[name] {
			t.Fatalf("missing tool %q", name)
		}
	}
}

func TestMCPMissingOwnerHeaderRejected(t *testing.T) {
	// 无 owner header，连接初始化就应被 401 拒绝。
	server := httptest.NewServer(New(&serviceFake{}, identity.TrustedHeaderAuthenticator{}))
	t.Cleanup(server.Close)
	client := mcp.NewClient(&mcp.Implementation{Name: "test", Version: "0"}, nil)
	transport := &mcp.StreamableClientTransport{
		Endpoint:             server.URL,
		DisableStandaloneSSE: true,
	}
	if _, err := client.Connect(t.Context(), transport, nil); err == nil {
		t.Fatal("unauthenticated MCP connect unexpectedly succeeded")
	}
}

func TestMCPToolDelegatesOnceWithOwner(t *testing.T) {
	svc := &serviceFake{}
	session := connect(t, svc, "owner-a")
	result, err := session.CallTool(t.Context(), &mcp.CallToolParams{
		Name:      "register_device",
		Arguments: map[string]any{"device_id": "dev-a"},
	})
	if err != nil {
		t.Fatal(err)
	}
	if result.IsError {
		t.Fatalf("tool reported error: %+v", result.Content)
	}
	if len(svc.calls) != 1 || svc.calls[0] != "RegisterDevice" {
		t.Fatalf("calls = %v, want single RegisterDevice", svc.calls)
	}
	if svc.lastOwner != "owner-a" {
		t.Fatalf("owner = %q, want owner-a", svc.lastOwner)
	}
}

func TestMCPToolErrorMapsToIsError(t *testing.T) {
	svc := &serviceFake{err: &core.Error{Code: core.CodeForbidden}}
	session := connect(t, svc, "owner-a")
	result, err := session.CallTool(t.Context(), &mcp.CallToolParams{
		Name:      "get_app",
		Arguments: map[string]any{"app_id": "app-a"},
	})
	if err != nil {
		t.Fatal(err)
	}
	if !result.IsError {
		t.Fatal("expected IsError result")
	}
	text := textOf(result)
	if text != string(core.CodeForbidden) {
		t.Fatalf("error content = %q, want %q", text, core.CodeForbidden)
	}
}

func TestMCPInternalErrorIsSanitized(t *testing.T) {
	const sentinel = "repository sentinel with dsn=secret"
	svc := &serviceFake{err: errors.New(sentinel)}
	session := connect(t, svc, "owner-a")
	result, err := session.CallTool(t.Context(), &mcp.CallToolParams{
		Name:      "get_app",
		Arguments: map[string]any{"app_id": "app-a"},
	})
	if err != nil {
		t.Fatal(err)
	}
	if !result.IsError {
		t.Fatal("expected IsError result")
	}
	text := textOf(result)
	if text != string(core.CodeUnavailable) {
		t.Fatalf("error content = %q, want %q", text, core.CodeUnavailable)
	}
	if strings.Contains(text, sentinel) || strings.Contains(text, "secret") {
		t.Fatalf("internal error leaked: %q", text)
	}
}

func TestMCPSendFramePassesRawBytesUnchanged(t *testing.T) {
	svc := &serviceFake{}
	session := connect(t, svc, "owner-a")
	// 带特意保留的空白与未知 method，验证 relay 收到的原始字节不被重编码。
	frameJSON := "{\n  \"source\":{\"role\":\"client\",\"id\":\"app-a\"},\n  \"target\":{\"role\":\"device\",\"id\":\"dev-a\"},\n  \"kind\":\"event\",\n  \"payload\":{\"method\":\"unknown.x\",\"v\":[1,  2]}\n}"
	result, err := session.CallTool(t.Context(), &mcp.CallToolParams{
		Name:      "send_frame",
		Arguments: map[string]any{"app_id": "app-a", "frame_json": frameJSON},
	})
	if err != nil {
		t.Fatal(err)
	}
	if result.IsError {
		t.Fatalf("send_frame error: %+v", result.Content)
	}
	if len(svc.calls) != 1 || svc.calls[0] != "RelayAsApp" {
		t.Fatalf("calls = %v, want single RelayAsApp", svc.calls)
	}
	if string(svc.lastRaw) != frameJSON {
		t.Fatalf("relay raw bytes were re-encoded:\n got: %q\nwant: %q", svc.lastRaw, frameJSON)
	}
}

func TestMCPSendFrameUsesSharedCoreRelay(t *testing.T) {
	repo := &relayRepositoryFake{
		apps: map[string]binding.App{
			"owner-a\x00app-a": {ID: "app-a", OwnershipRef: "owner-a", Status: binding.StatusActive},
		},
	}
	ch := &relayChannelFake{}
	cloud, err := core.New(repo, ch, nil, core.Config{})
	if err != nil {
		t.Fatal(err)
	}
	session := connect(t, cloud, "owner-a")

	spoof := `{"source":{"role":"client","id":"app-b"},"target":{"role":"device","id":"dev-a"},"kind":"event","payload":{}}`
	result, err := session.CallTool(t.Context(), &mcp.CallToolParams{
		Name:      "send_frame",
		Arguments: map[string]any{"app_id": "app-a", "frame_json": spoof},
	})
	if err != nil {
		t.Fatal(err)
	}
	if !result.IsError || textOf(result) != string(core.CodeInvalidArgument) {
		t.Fatalf("source spoof result = isError:%v content:%q", result.IsError, textOf(result))
	}
	if _, payloads := ch.snapshot(); len(payloads) != 0 {
		t.Fatalf("source-spoofed frame was published: %d", len(payloads))
	}

	ungranted := "{\n  \"source\":{\"role\":\"client\",\"id\":\"app-a\"},\n  \"target\":{\"role\":\"device\",\"id\":\"dev-a\"},\n  \"kind\":\"event\",\n  \"payload\":{\"method\":\"unknown.method\",\"v\":[1,  2]}\n}"
	result, err = session.CallTool(t.Context(), &mcp.CallToolParams{
		Name:      "send_frame",
		Arguments: map[string]any{"app_id": "app-a", "frame_json": ungranted},
	})
	if err != nil {
		t.Fatal(err)
	}
	if !result.IsError || textOf(result) != string(core.CodeForbidden) {
		t.Fatalf("no-grant result = isError:%v content:%q", result.IsError, textOf(result))
	}
	if _, payloads := ch.snapshot(); len(payloads) != 0 {
		t.Fatalf("ungranted frame was published: %d", len(payloads))
	}

	repo.allowRelay = true
	result, err = session.CallTool(t.Context(), &mcp.CallToolParams{
		Name:      "send_frame",
		Arguments: map[string]any{"app_id": "app-a", "frame_json": ungranted},
	})
	if err != nil {
		t.Fatal(err)
	}
	if result.IsError {
		t.Fatalf("granted frame rejected: %q", textOf(result))
	}
	topic, payloads := ch.snapshot()
	if topic != "iot/dev-a/down" || len(payloads) != 1 || string(payloads[0]) != ungranted {
		t.Fatalf("shared relay publication topic=%q payloads=%q", topic, payloads)
	}
}

func textOf(result *mcp.CallToolResult) string {
	for _, c := range result.Content {
		if tc, ok := c.(*mcp.TextContent); ok {
			return tc.Text
		}
	}
	return ""
}
