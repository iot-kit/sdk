package relay

import (
	"bytes"
	"context"
	"errors"
	"sync"
	"testing"

	"github.com/iot-kit/sdk/cloud-sdk/binding"
	"github.com/iot-kit/sdk/cloud-sdk/channel"
)

type authorizerFake struct {
	apps   map[string]binding.App
	denied map[string]error
}

func newAuthorizerFake() *authorizerFake {
	return &authorizerFake{
		apps:   make(map[string]binding.App),
		denied: make(map[string]error),
	}
}

func (f *authorizerFake) GetApp(_ context.Context, ownershipRef, appID string) (binding.App, error) {
	app, ok := f.apps[ownershipRef+"/"+appID]
	if !ok {
		return binding.App{}, binding.ErrNotFound
	}
	return app, nil
}

func (f *authorizerFake) AuthorizeRelay(_ context.Context, source, target binding.Principal) error {
	err, ok := f.denied[string(source.Kind)+":"+source.ID+">"+string(target.Kind)+":"+target.ID]
	if !ok {
		return nil
	}
	return err
}

type captureChannel struct {
	mu     sync.Mutex
	sent   []publication
	pubErr error
}

type publication struct {
	topic   string
	payload []byte
}

func (c *captureChannel) Publish(topic string, payload []byte) error {
	c.mu.Lock()
	c.sent = append(c.sent, publication{topic: topic, payload: bytes.Clone(payload)})
	c.mu.Unlock()
	return c.pubErr
}

func (*captureChannel) Subscribe(string, func(string, []byte)) error { return nil }
func (*captureChannel) Close() error                                 { return nil }

func (c *captureChannel) published() []publication {
	c.mu.Lock()
	defer c.mu.Unlock()
	return append([]publication(nil), c.sent...)
}

const appFrame = `{
  "source":{"role":"client","id":"app-a"},
  "target":{"role":"device","id":"dev-a"},
  "kind":"req",
  "request_id":7,
  "payload":{"method":"unknown.method","params":{"spacing": [1,  2]}}
}`

const deviceFrame = `{
  "source":{"role":"device","id":"dev-a"},
  "target":{"role":"client","id":"app-a"},
  "kind":"event",
  "payload":{"method":"unknown.event","value":1}
}`

func TestHandleIngressAppToDevicePreservesRawBytes(t *testing.T) {
	ch := &captureChannel{}
	r := New(newAuthorizerFake(), ch)
	raw := []byte(appFrame)

	if err := r.HandleIngress(t.Context(), "app/app-a/send", raw); err != nil {
		t.Fatal(err)
	}
	got := ch.published()
	if len(got) != 1 {
		t.Fatalf("published %d messages, want 1", len(got))
	}
	if got[0].topic != "iot/dev-a/down" {
		t.Fatalf("topic = %q", got[0].topic)
	}
	if !bytes.Equal(got[0].payload, raw) {
		t.Fatalf("relay re-encoded bytes\n got: %s\nwant: %s", got[0].payload, raw)
	}
}

func TestHandleIngressDeviceToApp(t *testing.T) {
	ch := &captureChannel{}
	r := New(newAuthorizerFake(), ch)
	if err := r.HandleIngress(t.Context(), "iot/dev-a/up", []byte(deviceFrame)); err != nil {
		t.Fatal(err)
	}
	got := ch.published()
	if len(got) != 1 || got[0].topic != "app/app-a/recv" {
		t.Fatalf("unexpected publications: %+v", got)
	}
}

func TestHandleIngressRejectsSourceSpoofing(t *testing.T) {
	ch := &captureChannel{}
	r := New(newAuthorizerFake(), ch)
	raw := []byte(`{
	  "source":{"role":"client","id":"app-b"},
	  "target":{"role":"device","id":"dev-a"},
	  "kind":"event","payload":{}
	}`)
	err := r.HandleIngress(t.Context(), "app/app-a/send", raw)
	if !errors.Is(err, ErrSourceMismatch) {
		t.Fatalf("error = %v, want ErrSourceMismatch", err)
	}
	if len(ch.published()) != 0 {
		t.Fatal("spoofed frame was published")
	}
}

func TestHandleIngressRejectsInvalidDirection(t *testing.T) {
	tests := []struct {
		name  string
		topic string
		raw   string
	}{
		{
			name:  "app target app",
			topic: "app/app-a/send",
			raw:   `{"source":{"role":"client","id":"app-a"},"target":{"role":"client","id":"app-b"},"kind":"event","payload":{}}`,
		},
		{
			name:  "device target device",
			topic: "iot/dev-a/up",
			raw:   `{"source":{"role":"device","id":"dev-a"},"target":{"role":"device","id":"dev-b"},"kind":"event","payload":{}}`,
		},
		{
			name:  "source role wrong",
			topic: "app/app-a/send",
			raw:   `{"source":{"role":"device","id":"app-a"},"target":{"role":"device","id":"dev-a"},"kind":"event","payload":{}}`,
		},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			ch := &captureChannel{}
			r := New(newAuthorizerFake(), ch)
			if err := r.HandleIngress(t.Context(), tt.topic, []byte(tt.raw)); err == nil {
				t.Fatal("invalid frame was accepted")
			}
			if len(ch.published()) != 0 {
				t.Fatal("invalid frame was published")
			}
		})
	}
}

func TestHandleIngressRejectsRepositoryDenials(t *testing.T) {
	for name, deny := range map[string]error{
		"unregistered": binding.ErrNotFound,
		"disabled":     binding.ErrForbidden,
		"no grant":     binding.ErrForbidden,
		"direction":    binding.ErrForbidden,
	} {
		t.Run(name, func(t *testing.T) {
			auth := newAuthorizerFake()
			auth.denied["app:app-a>device:dev-a"] = deny
			ch := &captureChannel{}
			r := New(auth, ch)
			if err := r.HandleIngress(t.Context(), "app/app-a/send", []byte(appFrame)); !errors.Is(err, ErrDenied) {
				t.Fatalf("error = %v, want ErrDenied", err)
			}
			if len(ch.published()) != 0 {
				t.Fatal("denied frame was published")
			}
		})
	}
}

func TestHandleIngressRejectsBadFrameAndTopic(t *testing.T) {
	ch := &captureChannel{}
	r := New(newAuthorizerFake(), ch)
	if err := r.HandleIngress(t.Context(), "app/app-a/send", []byte("not json")); !errors.Is(err, ErrBadFrame) {
		t.Fatalf("bad frame error = %v", err)
	}
	if err := r.HandleIngress(t.Context(), "app/+/send", []byte(appFrame)); !errors.Is(err, ErrInvalidIngress) {
		t.Fatalf("bad topic error = %v", err)
	}
}

func TestHandleIngressFrameKindRequestIDPairing(t *testing.T) {
	tests := []struct {
		name    string
		header  string
		wantErr error
	}{
		{
			name:   "request with request id",
			header: `"kind":"req","request_id":1`,
		},
		{
			name:   "response with request id",
			header: `"kind":"resp","request_id":1`,
		},
		{
			name:   "event without request id",
			header: `"kind":"event"`,
		},
		{
			name:    "request without request id",
			header:  `"kind":"req"`,
			wantErr: ErrBadFrame,
		},
		{
			name:    "response without request id",
			header:  `"kind":"resp"`,
			wantErr: ErrBadFrame,
		},
		{
			name:    "event with request id",
			header:  `"kind":"event","request_id":1`,
			wantErr: ErrBadFrame,
		},
		{
			name:    "empty kind",
			header:  `"kind":""`,
			wantErr: ErrBadFrame,
		},
		{
			name:    "unknown kind",
			header:  `"kind":"notification"`,
			wantErr: ErrBadFrame,
		},
		{
			name:    "missing kind",
			header:  `"request_id":1`,
			wantErr: ErrBadFrame,
		},
	}

	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			ch := &captureChannel{}
			r := New(newAuthorizerFake(), ch)
			raw := []byte(`{"source":{"role":"client","id":"app-a"},"target":{"role":"device","id":"dev-a"},` + tt.header + `,"payload":{"method":"unknown.method"}}`)

			err := r.HandleIngress(t.Context(), "app/app-a/send", raw)
			if !errors.Is(err, tt.wantErr) {
				t.Fatalf("error = %v, want %v", err, tt.wantErr)
			}
			if tt.wantErr != nil && len(ch.published()) != 0 {
				t.Fatal("invalid frame was published")
			}
			if tt.wantErr == nil && len(ch.published()) != 1 {
				t.Fatalf("published %d messages, want 1", len(ch.published()))
			}
		})
	}
}

func TestRelayAsAppChecksOwnershipThenUsesSamePath(t *testing.T) {
	auth := newAuthorizerFake()
	auth.apps["scope-a/app-a"] = binding.App{ID: "app-a", Status: binding.StatusActive}
	ch := &captureChannel{}
	r := New(auth, ch)

	if err := r.RelayAsApp(t.Context(), "scope-a", "app-a", []byte(appFrame)); err != nil {
		t.Fatal(err)
	}
	if err := r.RelayAsApp(t.Context(), "scope-b", "app-a", []byte(appFrame)); !errors.Is(err, ErrForbidden) {
		t.Fatalf("cross-scope error = %v, want ErrForbidden", err)
	}
	if got := ch.published(); len(got) != 1 || got[0].topic != "iot/dev-a/down" {
		t.Fatalf("unexpected publications: %+v", got)
	}
}

func TestHandleIngressDeliveryFailure(t *testing.T) {
	ch := &captureChannel{pubErr: errors.New("broker unavailable")}
	r := New(newAuthorizerFake(), ch)
	err := r.HandleIngress(t.Context(), "app/app-a/send", []byte(appFrame))
	if !errors.Is(err, ErrDelivery) {
		t.Fatalf("error = %v, want ErrDelivery", err)
	}
}

func TestCaptureChannelImplementsChannel(t *testing.T) {
	var _ channel.Channel = (*captureChannel)(nil)
}
