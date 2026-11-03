package channel

import (
	"os"
	"testing"
	"time"

	mqtt "github.com/eclipse/paho.mqtt.golang"
)

// dynsec 越权硬门（需求 5.7 / 12.2）：即使客户端伪造 topic，broker 第一道门就
// 必须拒绝。断言方式贴 design §12.2 —— 用 cloud principal 作 observer 订通配入口，
// 越权 publish 不得到达 cloud；越权 subscribe 必须 SUBACK 失败。
//
// 安全硬测试，无 broker 环境时 skip 并标待环境验证。前置：broker 启用 dynsec，
// 已用 provision-principal.sh 建好 app:A / app:B / device:A 的 exact-topic 账号，
// 以及 cloud principal。所需环境变量：
//
//	IOT_TEST_BROKER_URL        mqtt://127.0.0.1:1883
//	IOT_TEST_CLOUD_USER        cloud principal 用户名（默认 cloud）
//	IOT_TEST_CLOUD_PASSWORD
//	IOT_TEST_APP_A_PASSWORD
//	IOT_TEST_APP_B_PASSWORD
//	IOT_TEST_DEVICE_A_PASSWORD
func requireBrokerEnv(t *testing.T) string {
	t.Helper()
	url := os.Getenv("IOT_TEST_BROKER_URL")
	if url == "" {
		t.Skip("IOT_TEST_BROKER_URL not set; dynsec integration requires a provisioned Mosquitto")
	}
	return url
}

func connectPrincipal(t *testing.T, url, username, password string) mqtt.Client {
	t.Helper()
	opts := mqtt.NewClientOptions().
		AddBroker(url).
		SetClientID("test-" + username + "-" + time.Now().Format("150405.000")).
		SetUsername(username).
		SetPassword(password).
		SetConnectTimeout(5 * time.Second)
	client := mqtt.NewClient(opts)
	token := client.Connect()
	if !token.WaitTimeout(5 * time.Second) {
		t.Fatalf("connect %s: timeout", username)
	}
	if err := token.Error(); err != nil {
		t.Fatalf("connect %s: %v", username, err)
	}
	t.Cleanup(func() { client.Disconnect(100) })
	return client
}

func TestDynsecDeniesCrossPrincipalPublish(t *testing.T) {
	url := requireBrokerEnv(t)
	cloudUser := envOrDefault("IOT_TEST_CLOUD_USER", "cloud")
	cloudPass := os.Getenv("IOT_TEST_CLOUD_PASSWORD")
	appAPass := os.Getenv("IOT_TEST_APP_A_PASSWORD")
	devAPass := os.Getenv("IOT_TEST_DEVICE_A_PASSWORD")
	if cloudPass == "" || appAPass == "" || devAPass == "" {
		t.Skip("cloud/app/device test passwords not set")
	}

	// cloud observer 订通配入口。
	cloud := connectPrincipal(t, url, cloudUser, cloudPass)
	seen := make(chan string, 8)
	for _, filter := range []string{"app/+/send", "iot/+/up"} {
		tok := cloud.Subscribe(filter, 1, func(_ mqtt.Client, m mqtt.Message) { seen <- m.Topic() })
		if !tok.WaitTimeout(3*time.Second) || tok.Error() != nil {
			t.Fatalf("cloud subscribe %s failed: %v", filter, tok.Error())
		}
	}

	appA := connectPrincipal(t, url, "app:A", appAPass)
	devA := connectPrincipal(t, url, "device:A", devAPass)

	// 1. 合法 publish 必须到达 cloud。
	appA.Publish("app/A/send", 1, false, []byte("legit")).WaitTimeout(2 * time.Second)
	if !waitFor(seen, "app/A/send", 2*time.Second) {
		t.Fatal("cloud did not receive legitimate app/A/send")
	}

	// 2. 越权 publish 不得到达 cloud。
	appA.Publish("app/B/send", 1, false, []byte("spoof")).WaitTimeout(2 * time.Second)
	devA.Publish("iot/B/up", 1, false, []byte("spoof")).WaitTimeout(2 * time.Second)
	if topic := drain(seen, 1500*time.Millisecond); topic != "" {
		t.Fatalf("cloud received cross-principal publish on %q — dynsec did not deny", topic)
	}
}

func TestDynsecDeniesCrossPrincipalSubscribe(t *testing.T) {
	url := requireBrokerEnv(t)
	appAPass := os.Getenv("IOT_TEST_APP_A_PASSWORD")
	if appAPass == "" {
		t.Skip("IOT_TEST_APP_A_PASSWORD not set")
	}
	appA := connectPrincipal(t, url, "app:A", appAPass)

	// 自己的 recv 订阅成功。
	ok := appA.Subscribe("app/A/recv", 1, func(mqtt.Client, mqtt.Message) {})
	if !ok.WaitTimeout(3*time.Second) || ok.Error() != nil {
		t.Fatalf("app:A subscribe to own recv failed: %v", ok.Error())
	}
	// 越权订阅他人 recv 与 device down 必须 SUBACK 失败。
	for _, topic := range []string{"app/B/recv", "iot/A/down"} {
		deny := appA.Subscribe(topic, 1, func(mqtt.Client, mqtt.Message) {})
		if !deny.WaitTimeout(3 * time.Second) {
			t.Fatalf("app:A subscribe to %q timed out", topic)
		}
		if deny.Error() != nil {
			t.Fatalf("app:A subscribe to %q returned transport error before SUBACK: %v", topic, deny.Error())
		}
		sub, ok := deny.(*mqtt.SubscribeToken)
		if !ok {
			t.Fatalf("app:A subscribe to %q returned token %T, want *mqtt.SubscribeToken", topic, deny)
		}
		if grant := sub.Result()[topic]; grant != 0x80 {
			t.Fatalf("app:A subscribe to %q was not denied by dynsec", topic)
		}
	}
}

func envOrDefault(key, def string) string {
	if v := os.Getenv(key); v != "" {
		return v
	}
	return def
}

func waitFor(ch <-chan string, want string, timeout time.Duration) bool {
	deadline := time.After(timeout)
	for {
		select {
		case got := <-ch:
			if got == want {
				return true
			}
		case <-deadline:
			return false
		}
	}
}

func drain(ch <-chan string, wait time.Duration) string {
	select {
	case got := <-ch:
		return got
	case <-time.After(wait):
		return ""
	}
}
