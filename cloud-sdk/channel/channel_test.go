package channel

import (
	"errors"
	"net/url"
	"reflect"
	"strings"
	"sync"
	"testing"
)

func TestParseIngress(t *testing.T) {
	app, err := ParseIngress("app/app-1/send")
	if err != nil || app.Kind != IngressApp || app.ID != "app-1" {
		t.Fatalf("app ingress = %+v, err=%v", app, err)
	}
	device, err := ParseIngress("iot/dev_1/up")
	if err != nil || device.Kind != IngressDevice || device.ID != "dev_1" {
		t.Fatalf("device ingress = %+v, err=%v", device, err)
	}
}

func TestParseIngressRejectsEgressWildcardAndInjection(t *testing.T) {
	for _, topic := range []string{
		"app/app-1/recv",
		"iot/dev-1/down",
		"app/+/send",
		"app/app-1/send/extra",
		"app/app/1/send",
		"app//send",
	} {
		if _, err := ParseIngress(topic); !errors.Is(err, ErrInvalidTopic) {
			t.Errorf("ParseIngress(%q) err = %v, want ErrInvalidTopic", topic, err)
		}
	}
}

func TestParseEndpoint(t *testing.T) {
	cases := map[string]struct {
		kind string
		id   string
		leaf string
	}{
		"app/a/send": {IngressApp, "a", "send"},
		"app/a/recv": {IngressApp, "a", "recv"},
		"iot/d/up":   {IngressDevice, "d", "up"},
		"iot/d/down": {IngressDevice, "d", "down"},
	}
	for topic, want := range cases {
		got, leaf, err := ParseEndpoint(topic)
		if err != nil {
			t.Errorf("ParseEndpoint(%q): %v", topic, err)
			continue
		}
		if got.Kind != want.kind || got.ID != want.id || leaf != want.leaf {
			t.Errorf("ParseEndpoint(%q) = %+v/%s", topic, got, leaf)
		}
	}
}

func TestMQTTRequiresTLSWhenConfigured(t *testing.T) {
	_, err := NewMQTT(t.Context(), MQTTConfig{URL: "mqtt://localhost:1883", RequireTLS: true})
	if !errors.Is(err, ErrPlaintextDisallowed) {
		t.Fatalf("error = %v, want ErrPlaintextDisallowed", err)
	}
}

func TestMQTTRejectsUnsupportedScheme(t *testing.T) {
	_, err := NewMQTT(t.Context(), MQTTConfig{URL: "ws://localhost:1883"})
	if !errors.Is(err, ErrInvalidConfig) {
		t.Fatalf("error = %v, want ErrInvalidConfig", err)
	}
}

func TestMQTTPasswordFileErrorDoesNotLeakPath(t *testing.T) {
	secretPath := t.TempDir() + "/broker-password-must-not-appear"
	_, err := NewMQTT(t.Context(), MQTTConfig{
		URL:          "mqtt://localhost:1883",
		PasswordFile: secretPath,
	})
	if !errors.Is(err, ErrInvalidConfig) {
		t.Fatalf("error = %v, want ErrInvalidConfig", err)
	}
	if strings.Contains(err.Error(), secretPath) || strings.Contains(err.Error(), "broker-password-must-not-appear") {
		t.Fatalf("password file path leaked in error: %v", err)
	}
}

func TestBuildTLSConfigServerName(t *testing.T) {
	u, _ := url.Parse("mqtts://broker.example:8883")
	cfg, err := buildTLSConfig(u, "")
	if err != nil {
		t.Fatal(err)
	}
	if cfg.ServerName != "broker.example" || cfg.MinVersion < 0x0303 {
		t.Fatalf("unexpected tls config: %+v", cfg)
	}
}

func TestMQTTRestoreSubscriptionsUsesRegisteredHandlers(t *testing.T) {
	m := &MQTT{
		subscriptions: map[string]func(string, []byte){
			"app/+/send": func(string, []byte) {},
			"iot/+/up":   func(string, []byte) {},
		},
	}
	var mu sync.Mutex
	restored := make(map[string]bool)

	m.restoreSubscriptionsWith(func(filter string, _ func(string, []byte)) error {
		mu.Lock()
		restored[filter] = true
		mu.Unlock()
		return nil
	})

	mu.Lock()
	defer mu.Unlock()
	if !restored["app/+/send"] || !restored["iot/+/up"] {
		t.Fatalf("restored subscriptions = %v", restored)
	}
}

func TestIngressDispatcherIsBoundedFIFOAndCloses(t *testing.T) {
	d := newIngressDispatcher(2)
	started := make(chan struct{})
	release := make(chan struct{})
	var mu sync.Mutex
	var got []string
	handler := func(topic string, _ []byte) {
		if topic == "first" {
			close(started)
			<-release
		}
		mu.Lock()
		got = append(got, topic)
		mu.Unlock()
	}

	if err := d.enqueue(ingressMessage{topic: "first", handler: handler}); err != nil {
		t.Fatal(err)
	}
	<-started
	for _, topic := range []string{"second", "third"} {
		if err := d.enqueue(ingressMessage{topic: topic, handler: handler}); err != nil {
			t.Fatalf("enqueue %s while first handler is blocked: %v", topic, err)
		}
	}
	if err := d.enqueue(ingressMessage{topic: "overflow", handler: handler}); !errors.Is(err, ErrIngressQueueFull) {
		t.Fatalf("overflow error = %v, want ErrIngressQueueFull", err)
	}
	if err := d.enqueue(ingressMessage{topic: "after-overflow", handler: handler}); !errors.Is(err, ErrIngressClosed) {
		t.Fatalf("post-overflow error = %v, want ErrIngressClosed", err)
	}

	close(release)
	d.close()
	mu.Lock()
	defer mu.Unlock()
	if want := []string{"first", "second", "third"}; !reflect.DeepEqual(got, want) {
		t.Fatalf("dispatch order = %v, want %v", got, want)
	}
	if err := d.enqueue(ingressMessage{topic: "after-close", handler: handler}); !errors.Is(err, ErrIngressClosed) {
		t.Fatalf("closed error = %v, want ErrIngressClosed", err)
	}
}
