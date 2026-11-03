package s3store

import (
	"errors"
	"net/url"
	"strings"
	"testing"
	"time"

	"github.com/iot-kit/sdk/cloud-sdk/objectstore"
)

// testStore builds a presigner against fixed fake credentials. Presigning is a
// local signing operation; it reaches no network, so these are pure unit tests.
func testStore(t *testing.T) *Store {
	t.Helper()
	store, err := New(t.Context(), Config{
		Endpoint:        "http://127.0.0.1:9000",
		Region:          "us-east-1",
		Bucket:          "iot-private",
		AccessKeyID:     "test-access-key",
		SecretAccessKey: "test-secret-key-not-real",
		UsePathStyle:    true,
	})
	if err != nil {
		t.Fatal(err)
	}
	return store
}

func TestNewValidatesConfig(t *testing.T) {
	cases := map[string]Config{
		"missing region": {Bucket: "b", AccessKeyID: "k", SecretAccessKey: "s"},
		"missing bucket": {Region: "us-east-1", AccessKeyID: "k", SecretAccessKey: "s"},
		"missing creds":  {Region: "us-east-1", Bucket: "b"},
		"bad endpoint":   {Region: "us-east-1", Bucket: "b", AccessKeyID: "k", SecretAccessKey: "s", Endpoint: "://bad"},
	}
	for name, cfg := range cases {
		t.Run(name, func(t *testing.T) {
			if _, err := New(t.Context(), cfg); !errors.Is(err, objectstore.ErrInvalidArgument) {
				t.Fatalf("New error = %v, want ErrInvalidArgument", err)
			}
		})
	}
}

func TestPresignPutContainsKeyAndExpiry(t *testing.T) {
	store := testStore(t)
	key := "owners/abc123/deadbeef"
	rawURL, headers, err := store.PresignPut(t.Context(), key, "image/png", 15*time.Minute)
	if err != nil {
		t.Fatal(err)
	}
	if headers["Content-Type"] != "image/png" {
		t.Fatalf("headers = %v, want Content-Type image/png", headers)
	}
	u, err := url.Parse(rawURL)
	if err != nil {
		t.Fatalf("parse presigned URL: %v", err)
	}
	// path-style bucket + key 应出现在路径里
	if !strings.Contains(u.Path, "iot-private") || !strings.Contains(u.Path, key) {
		t.Fatalf("URL path missing bucket/key: %q", u.Path)
	}
	expires := u.Query().Get("X-Amz-Expires")
	if expires != "900" {
		t.Fatalf("X-Amz-Expires = %q, want 900 (15m)", expires)
	}
	if u.Query().Get("X-Amz-Signature") == "" {
		t.Fatal("presigned URL missing signature")
	}
}

func TestPresignGetContainsKeyAndExpiry(t *testing.T) {
	store := testStore(t)
	key := "owners/abc123/cafe"
	rawURL, err := store.PresignGet(t.Context(), key, 60*time.Minute)
	if err != nil {
		t.Fatal(err)
	}
	u, err := url.Parse(rawURL)
	if err != nil {
		t.Fatalf("parse presigned URL: %v", err)
	}
	if !strings.Contains(u.Path, key) {
		t.Fatalf("URL path missing key: %q", u.Path)
	}
	if got := u.Query().Get("X-Amz-Expires"); got != "3600" {
		t.Fatalf("X-Amz-Expires = %q, want 3600 (60m)", got)
	}
}

func TestPresignRejectsInvalidInput(t *testing.T) {
	store := testStore(t)
	if _, _, err := store.PresignPut(t.Context(), "", "image/png", time.Minute); !errors.Is(err, objectstore.ErrInvalidArgument) {
		t.Fatalf("empty key PresignPut error = %v", err)
	}
	if _, _, err := store.PresignPut(t.Context(), "k", "", time.Minute); !errors.Is(err, objectstore.ErrInvalidArgument) {
		t.Fatalf("empty content-type PresignPut error = %v", err)
	}
	if _, err := store.PresignGet(t.Context(), "k", 0); !errors.Is(err, objectstore.ErrInvalidArgument) {
		t.Fatalf("zero-expiry PresignGet error = %v", err)
	}
	if _, err := store.Stat(t.Context(), ""); !errors.Is(err, objectstore.ErrInvalidArgument) {
		t.Fatalf("empty-key Stat error = %v", err)
	}
}
