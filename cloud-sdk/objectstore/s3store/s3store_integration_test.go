package s3store

import (
	"bytes"
	"context"
	"errors"
	"io"
	"net/http"
	"os"
	"testing"
	"time"

	"github.com/iot-kit/sdk/cloud-sdk/objectstore"
)

// MinIO 集成测试：走真实 S3 兼容服务完成「签 PUT → 直传 → 签 GET → 直下 →
// 内容一致」，并验证匿名直取被拒（需求 9 / 12.4）。无环境时 skip 并标待环境验证。
//
// 需要环境变量：
//
//	IOT_TEST_S3_ENDPOINT   如 http://127.0.0.1:9000
//	IOT_TEST_S3_BUCKET     已存在的私有 bucket
//	AWS_ACCESS_KEY_ID / AWS_SECRET_ACCESS_KEY
func integrationStore(t *testing.T) (*Store, string) {
	t.Helper()
	endpoint := os.Getenv("IOT_TEST_S3_ENDPOINT")
	bucket := os.Getenv("IOT_TEST_S3_BUCKET")
	if endpoint == "" || bucket == "" {
		t.Skip("IOT_TEST_S3_ENDPOINT / IOT_TEST_S3_BUCKET not set; MinIO integration requires docker environment")
	}
	store, err := New(t.Context(), Config{
		Endpoint:        endpoint,
		Region:          "us-east-1",
		Bucket:          bucket,
		AccessKeyID:     os.Getenv("AWS_ACCESS_KEY_ID"),
		SecretAccessKey: os.Getenv("AWS_SECRET_ACCESS_KEY"),
		UsePathStyle:    true,
	})
	if err != nil {
		t.Fatal(err)
	}
	return store, endpoint
}

func TestMinIOPresignRoundTripByteEqual(t *testing.T) {
	store, _ := integrationStore(t)
	ctx := context.Background()
	key := "owners/integration/" + time.Now().Format("150405.000000")
	content := []byte("hello iot-cloud presign roundtrip")

	putURL, headers, err := store.PresignPut(ctx, key, "text/plain", 5*time.Minute)
	if err != nil {
		t.Fatal(err)
	}
	// 客户端直传，字节不经业务服务器。
	req, _ := http.NewRequestWithContext(ctx, http.MethodPut, putURL, bytes.NewReader(content))
	for k, v := range headers {
		req.Header.Set(k, v)
	}
	resp, err := http.DefaultClient.Do(req)
	if err != nil {
		t.Fatal(err)
	}
	resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		t.Fatalf("PUT status = %d, want 200", resp.StatusCode)
	}

	if _, err := store.Stat(ctx, key); err != nil {
		t.Fatalf("Stat after upload: %v", err)
	}

	getURL, err := store.PresignGet(ctx, key, 5*time.Minute)
	if err != nil {
		t.Fatal(err)
	}
	getResp, err := http.Get(getURL)
	if err != nil {
		t.Fatal(err)
	}
	defer getResp.Body.Close()
	got, _ := io.ReadAll(getResp.Body)
	if !bytes.Equal(got, content) {
		t.Fatalf("downloaded bytes differ:\n got: %q\nwant: %q", got, content)
	}
}

func TestMinIOAnonymousAccessDenied(t *testing.T) {
	store, endpoint := integrationStore(t)
	ctx := context.Background()
	key := "owners/integration/anon-" + time.Now().Format("150405.000000")

	putURL, headers, err := store.PresignPut(ctx, key, "text/plain", 5*time.Minute)
	if err != nil {
		t.Fatal(err)
	}
	req, _ := http.NewRequestWithContext(ctx, http.MethodPut, putURL, bytes.NewReader([]byte("x")))
	for k, v := range headers {
		req.Header.Set(k, v)
	}
	resp, err := http.DefaultClient.Do(req)
	if err != nil {
		t.Fatal(err)
	}
	resp.Body.Close()

	// 无签名的匿名直取私有 bucket object 必须被拒（非 200）。
	bucket := os.Getenv("IOT_TEST_S3_BUCKET")
	anonURL := endpoint + "/" + bucket + "/" + key
	anonResp, err := http.Get(anonURL)
	if err != nil {
		t.Fatal(err)
	}
	defer anonResp.Body.Close()
	if anonResp.StatusCode == http.StatusOK {
		t.Fatalf("anonymous GET unexpectedly succeeded (status 200); bucket is not private")
	}
}

func TestMinIOStatMissingObject(t *testing.T) {
	store, _ := integrationStore(t)
	_, err := store.Stat(context.Background(), "owners/integration/definitely-missing-"+time.Now().Format("150405.000000"))
	if !errors.Is(err, objectstore.ErrNotFound) {
		t.Fatalf("Stat missing object error = %v, want ErrNotFound", err)
	}
}
