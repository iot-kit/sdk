package relay

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"os"
	"testing"
	"time"

	mqtt "github.com/eclipse/paho.mqtt.golang"

	"github.com/iot-kit/sdk/cloud-sdk/binding"
	"github.com/iot-kit/sdk/cloud-sdk/channel"
)

// MQTT 端到端闭环（需求 12.3）：app→云→device→云→app 的 Frame 往返，用真实
// Mosquitto + 真实 PostgreSQL，经同一 relay 核。删 Grant 后两方向均被拒。
//
// 无环境时 skip 并标待环境验证。所需环境变量（在已 provision 的 dev compose 里）：
//
//	IOT_TEST_BROKER_URL         mqtt://127.0.0.1:1883
//	IOT_TEST_DATABASE_URL       PostgreSQL DSN
//	IOT_TEST_CLOUD_USER/PASSWORD
//	IOT_TEST_APP_A_PASSWORD     app:A 账号密码
//	IOT_TEST_DEVICE_A_PASSWORD  device:A 账号密码（设备 ID 用 A 对齐 provision）
func TestMQTTEndToEndFrameRoundTrip(t *testing.T) {
	brokerURL := os.Getenv("IOT_TEST_BROKER_URL")
	dsn := os.Getenv("IOT_TEST_DATABASE_URL")
	cloudPass := os.Getenv("IOT_TEST_CLOUD_PASSWORD")
	appPass := os.Getenv("IOT_TEST_APP_A_PASSWORD")
	devPass := os.Getenv("IOT_TEST_DEVICE_A_PASSWORD")
	if brokerURL == "" || dsn == "" || cloudPass == "" || appPass == "" || devPass == "" {
		t.Skip("broker/DB/principal env not fully set; MQTT end-to-end requires dev compose")
	}
	ctx := context.Background()

	repo, err := binding.OpenPostgres(ctx, dsn)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = repo.Close() })

	const owner = "owner-e2e"
	const appID, deviceID = "A", "A" // 与 provision 的 app:A / device:A 对齐

	if _, err := repo.CreateApp(ctx, binding.App{ID: appID, OwnershipRef: owner, Status: binding.StatusActive}); err != nil && !errors.Is(err, binding.ErrExists) {
		t.Fatal(err)
	}
	if _, err := repo.CreateDevice(ctx, binding.Device{ID: deviceID, OwnershipRef: owner, Status: binding.StatusActive}); err != nil && !errors.Is(err, binding.ErrExists) {
		t.Fatal(err)
	}
	if _, err := repo.PutGrant(ctx, owner, binding.Grant{
		AppID: appID, DeviceID: deviceID, AppToDevice: true, DeviceToApp: true,
	}); err != nil {
		t.Fatal(err)
	}

	// cloud channel：订通配入口、发通配出口。
	cloudUser := os.Getenv("IOT_TEST_CLOUD_USER")
	if cloudUser == "" {
		cloudUser = "cloud"
	}
	// NewMQTT 从 PasswordFile 读密码；cloud 密码走临时文件，不进程序参数。
	ch := mqttWithPassword(t, ctx, brokerURL, cloudUser, cloudPass)
	t.Cleanup(func() { _ = ch.Close() })

	r := New(repo, ch)
	ingress := func(topic string, payload []byte) {
		_ = r.HandleIngress(context.Background(), topic, payload)
	}
	if err := ch.Subscribe(channel.AppSendTopicFilter, ingress); err != nil {
		t.Fatal(err)
	}
	if err := ch.Subscribe(channel.UpTopicFilter, ingress); err != nil {
		t.Fatal(err)
	}

	// device:A 连接，订 down，收到后回 up。
	devClient := rawClient(t, brokerURL, "device:A", devPass)
	deviceGot := make(chan []byte, 16)
	subscribeRaw(t, devClient, channel.DownTopic(deviceID), func(p []byte) { deviceGot <- p })

	// app:A 连接，订 recv。
	appClient := rawClient(t, brokerURL, "app:A", appPass)
	appGot := make(chan []byte, 16)
	subscribeRaw(t, appClient, channel.AppRecvTopic(appID), func(p []byte) { appGot <- p })

	// app 发 Frame -> 云 -> device。
	reqFrame := []byte(`{"source":{"role":"client","id":"A"},"target":{"role":"device","id":"A"},"kind":"req","request_id":1,"payload":{"method":"x.y"}}`)
	publishRaw(t, appClient, channel.AppSendTopic(appID), reqFrame)
	devFrame := mustReceive(t, deviceGot, "device did not receive relayed frame")

	// device 回 Frame -> 云 -> app。payload 用未知 method，验证透传不解析。
	respFrame := []byte(`{"source":{"role":"device","id":"A"},"target":{"role":"client","id":"A"},"kind":"resp","request_id":1,"payload":{"unknown_business":[1,2,3]}}`)
	publishRaw(t, devClient, channel.UpTopic(deviceID), respFrame)
	appFrame := mustReceive(t, appGot, "app did not receive relayed response")

	if string(devFrame) != string(reqFrame) {
		t.Fatalf("device frame re-encoded:\n got %s\nwant %s", devFrame, reqFrame)
	}
	if string(appFrame) != string(respFrame) {
		t.Fatalf("app frame re-encoded:\n got %s\nwant %s", appFrame, respFrame)
	}

	// A burst must remain FIFO and complete well below the former 5-second
	// per-message stall caused by publishing inside Paho's ordered callback.
	const burstCount = 8
	burstStarted := time.Now()
	for i := 0; i < burstCount; i++ {
		frame := []byte(fmt.Sprintf(`{"source":{"role":"device","id":"A"},"target":{"role":"client","id":"A"},"kind":"event","payload":{"relay_burst":%d}}`, i))
		publishRaw(t, devClient, channel.UpTopic(deviceID), frame)
	}
	for i := 0; i < burstCount; i++ {
		want := fmt.Sprintf(`{"source":{"role":"device","id":"A"},"target":{"role":"client","id":"A"},"kind":"event","payload":{"relay_burst":%d}}`, i)
		if got := string(mustReceive(t, appGot, "app did not receive MQTT relay burst")); got != want {
			t.Fatalf("burst frame %d out of order:\n got %s\nwant %s", i, got, want)
		}
	}
	if elapsed := time.Since(burstStarted); elapsed >= 8*time.Second {
		t.Fatalf("MQTT relay burst took %v, want <8s", elapsed)
	}

	// 删 Grant，两方向都应被拒。
	if err := repo.DeleteGrant(ctx, owner, appID, deviceID); err != nil {
		t.Fatal(err)
	}
	drainChan(deviceGot)
	drainChan(appGot)
	revokedReq := []byte(`{"source":{"role":"client","id":"A"},"target":{"role":"device","id":"A"},"kind":"req","request_id":2,"payload":{"method":"revoked.req"}}`)
	revokedResp := []byte(`{"source":{"role":"device","id":"A"},"target":{"role":"client","id":"A"},"kind":"resp","request_id":2,"payload":{"method":"revoked.resp"}}`)
	publishRaw(t, appClient, channel.AppSendTopic(appID), revokedReq)
	publishRaw(t, devClient, channel.UpTopic(deviceID), revokedResp)
	if receivedMatchingWithin(deviceGot, "revoked.req", 1500*time.Millisecond) {
		t.Fatal("device received frame after grant revoked")
	}
	if receivedMatchingWithin(appGot, "revoked.resp", 1500*time.Millisecond) {
		t.Fatal("app received frame after grant revoked")
	}
}

// mqttWithPassword 用临时密码文件构造 cloud channel（NewMQTT 从文件读密码，
// 避免密码进程参数）。
func mqttWithPassword(t *testing.T, ctx context.Context, url, user, password string) channel.Channel {
	t.Helper()
	f, err := os.CreateTemp(t.TempDir(), "broker-pass")
	if err != nil {
		t.Fatal(err)
	}
	if _, err := f.WriteString(password); err != nil {
		t.Fatal(err)
	}
	f.Close()
	ch, err := channel.NewMQTT(ctx, channel.MQTTConfig{URL: url, Username: user, PasswordFile: f.Name()})
	if err != nil {
		t.Fatal(err)
	}
	return ch
}

func rawClient(t *testing.T, url, username, password string) mqtt.Client {
	t.Helper()
	opts := mqtt.NewClientOptions().
		AddBroker(url).
		SetClientID("e2e-" + username + "-" + time.Now().Format("150405.000")).
		SetUsername(username).
		SetPassword(password).
		SetConnectTimeout(5 * time.Second)
	client := mqtt.NewClient(opts)
	tok := client.Connect()
	if !tok.WaitTimeout(5*time.Second) || tok.Error() != nil {
		t.Fatalf("connect %s: %v", username, tok.Error())
	}
	t.Cleanup(func() { client.Disconnect(100) })
	return client
}

func subscribeRaw(t *testing.T, client mqtt.Client, topic string, cb func([]byte)) {
	t.Helper()
	tok := client.Subscribe(topic, 1, func(_ mqtt.Client, m mqtt.Message) { cb(m.Payload()) })
	if !tok.WaitTimeout(3*time.Second) || tok.Error() != nil {
		t.Fatalf("subscribe %s: %v", topic, tok.Error())
	}
}

func publishRaw(t *testing.T, client mqtt.Client, topic string, payload []byte) {
	t.Helper()
	tok := client.Publish(topic, 1, false, payload)
	if !tok.WaitTimeout(3*time.Second) || tok.Error() != nil {
		t.Fatalf("publish %s: %v", topic, tok.Error())
	}
}

func mustReceive(t *testing.T, ch <-chan []byte, msg string) []byte {
	t.Helper()
	select {
	case p := <-ch:
		return p
	case <-time.After(5 * time.Second):
		t.Fatal(msg)
		return nil
	}
}

func receivedMatchingWithin(ch <-chan []byte, marker string, d time.Duration) bool {
	deadline := time.After(d)
	for {
		select {
		case payload := <-ch:
			if bytes.Contains(payload, []byte(marker)) {
				return true
			}
		case <-deadline:
			return false
		}
	}
}

func drainChan(ch chan []byte) {
	for {
		select {
		case <-ch:
		default:
			return
		}
	}
}
