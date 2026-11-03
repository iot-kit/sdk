package core

import (
	"bytes"
	"context"
	"crypto/sha256"
	"encoding/hex"
	"errors"
	"fmt"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/iot-kit/sdk/cloud-sdk/binding"
	"github.com/iot-kit/sdk/cloud-sdk/channel"
	"github.com/iot-kit/sdk/cloud-sdk/objectstore"
)

type repositoryFake struct {
	mu sync.Mutex

	devices map[string]binding.Device
	apps    map[string]binding.App
	grants  map[string]binding.Grant
	files   map[string]binding.FileObject

	calls               []string
	createFileObjectErr error
	authorizeErr        error
}

func newRepositoryFake() *repositoryFake {
	return &repositoryFake{
		devices: make(map[string]binding.Device),
		apps:    make(map[string]binding.App),
		grants:  make(map[string]binding.Grant),
		files:   make(map[string]binding.FileObject),
	}
}

func resourceKey(owner, id string) string {
	return owner + "\x00" + id
}

func grantKey(owner, appID, deviceID string) string {
	return owner + "\x00" + appID + "\x00" + deviceID
}

func (r *repositoryFake) record(call string) {
	r.mu.Lock()
	r.calls = append(r.calls, call)
	r.mu.Unlock()
}

func (r *repositoryFake) CreateDevice(_ context.Context, device binding.Device) (binding.Device, error) {
	r.record("CreateDevice")
	key := resourceKey(device.OwnershipRef, device.ID)
	r.mu.Lock()
	defer r.mu.Unlock()
	if _, ok := r.devices[key]; ok {
		return binding.Device{}, binding.ErrExists
	}
	device.CreatedAt, device.UpdatedAt = 10, 10
	r.devices[key] = device
	return device, nil
}

func (r *repositoryFake) GetDevice(_ context.Context, owner, id string) (binding.Device, error) {
	r.record("GetDevice")
	r.mu.Lock()
	defer r.mu.Unlock()
	device, ok := r.devices[resourceKey(owner, id)]
	if !ok {
		return binding.Device{}, binding.ErrNotFound
	}
	return device, nil
}

func (r *repositoryFake) ListDevices(_ context.Context, owner string) ([]binding.Device, error) {
	r.record("ListDevices")
	r.mu.Lock()
	defer r.mu.Unlock()
	out := []binding.Device{}
	for _, device := range r.devices {
		if device.OwnershipRef == owner {
			out = append(out, device)
		}
	}
	return out, nil
}

func (r *repositoryFake) CreateApp(_ context.Context, app binding.App) (binding.App, error) {
	r.record("CreateApp")
	key := resourceKey(app.OwnershipRef, app.ID)
	r.mu.Lock()
	defer r.mu.Unlock()
	if _, ok := r.apps[key]; ok {
		return binding.App{}, binding.ErrExists
	}
	app.CreatedAt, app.UpdatedAt = 20, 20
	r.apps[key] = app
	return app, nil
}

func (r *repositoryFake) GetApp(_ context.Context, owner, id string) (binding.App, error) {
	r.record("GetApp")
	r.mu.Lock()
	defer r.mu.Unlock()
	app, ok := r.apps[resourceKey(owner, id)]
	if !ok {
		return binding.App{}, binding.ErrNotFound
	}
	return app, nil
}

func (r *repositoryFake) ListApps(_ context.Context, owner string) ([]binding.App, error) {
	r.record("ListApps")
	r.mu.Lock()
	defer r.mu.Unlock()
	out := []binding.App{}
	for _, app := range r.apps {
		if app.OwnershipRef == owner {
			out = append(out, app)
		}
	}
	return out, nil
}

func (r *repositoryFake) PutGrant(_ context.Context, owner string, grant binding.Grant) (binding.Grant, error) {
	r.record("PutGrant")
	r.mu.Lock()
	defer r.mu.Unlock()
	if _, ok := r.apps[resourceKey(owner, grant.AppID)]; !ok {
		return binding.Grant{}, binding.ErrNotFound
	}
	if _, ok := r.devices[resourceKey(owner, grant.DeviceID)]; !ok {
		return binding.Grant{}, binding.ErrNotFound
	}
	key := grantKey(owner, grant.AppID, grant.DeviceID)
	if prior, ok := r.grants[key]; ok {
		grant.CreatedAt = prior.CreatedAt
	} else {
		grant.CreatedAt = 30
	}
	grant.UpdatedAt = 31
	r.grants[key] = grant
	return grant, nil
}

func (r *repositoryFake) GetGrant(_ context.Context, owner, appID, deviceID string) (binding.Grant, error) {
	r.record("GetGrant")
	r.mu.Lock()
	defer r.mu.Unlock()
	grant, ok := r.grants[grantKey(owner, appID, deviceID)]
	if !ok {
		return binding.Grant{}, binding.ErrNotFound
	}
	return grant, nil
}

func (r *repositoryFake) DeleteGrant(_ context.Context, owner, appID, deviceID string) error {
	r.record("DeleteGrant")
	r.mu.Lock()
	defer r.mu.Unlock()
	key := grantKey(owner, appID, deviceID)
	if _, ok := r.grants[key]; !ok {
		return binding.ErrNotFound
	}
	delete(r.grants, key)
	return nil
}

func (r *repositoryFake) AuthorizeRelay(_ context.Context, source, target binding.Principal) error {
	r.record("AuthorizeRelay")
	r.mu.Lock()
	defer r.mu.Unlock()
	if r.authorizeErr != nil {
		return r.authorizeErr
	}
	var appID, deviceID string
	var wantedAppToDevice bool
	switch source.Kind {
	case binding.ResourceApp:
		appID, deviceID, wantedAppToDevice = source.ID, target.ID, true
	case binding.ResourceDevice:
		appID, deviceID = target.ID, source.ID
	default:
		return binding.ErrForbidden
	}
	app, appOK := r.appsByID(appID)
	device, deviceOK := r.devicesByID(deviceID)
	if !appOK || !deviceOK {
		return binding.ErrNotFound
	}
	if app.OwnershipRef != device.OwnershipRef ||
		app.Status != binding.StatusActive ||
		device.Status != binding.StatusActive {
		return binding.ErrForbidden
	}
	grant, ok := r.grants[grantKey(app.OwnershipRef, appID, deviceID)]
	if !ok {
		return binding.ErrForbidden
	}
	if wantedAppToDevice && !grant.AppToDevice || !wantedAppToDevice && !grant.DeviceToApp {
		return binding.ErrForbidden
	}
	return nil
}

func (r *repositoryFake) appsByID(id string) (binding.App, bool) {
	for _, app := range r.apps {
		if app.ID == id {
			return app, true
		}
	}
	return binding.App{}, false
}

func (r *repositoryFake) devicesByID(id string) (binding.Device, bool) {
	for _, device := range r.devices {
		if device.ID == id {
			return device, true
		}
	}
	return binding.Device{}, false
}

func (r *repositoryFake) CreateFileObject(_ context.Context, object binding.FileObject) (binding.FileObject, error) {
	r.record("CreateFileObject")
	if r.createFileObjectErr != nil {
		return binding.FileObject{}, r.createFileObjectErr
	}
	r.mu.Lock()
	defer r.mu.Unlock()
	key := resourceKey(object.OwnershipRef, object.ObjectKey)
	if _, ok := r.files[key]; ok {
		return binding.FileObject{}, binding.ErrExists
	}
	object.CreatedAt = 40
	r.files[key] = object
	return object, nil
}

func (r *repositoryFake) GetFileObject(_ context.Context, owner, objectKey string) (binding.FileObject, error) {
	r.record("GetFileObject")
	r.mu.Lock()
	defer r.mu.Unlock()
	object, ok := r.files[resourceKey(owner, objectKey)]
	if !ok {
		return binding.FileObject{}, binding.ErrNotFound
	}
	return object, nil
}

func (r *repositoryFake) Close() error { return nil }

func (r *repositoryFake) callSnapshot() []string {
	r.mu.Lock()
	defer r.mu.Unlock()
	return append([]string(nil), r.calls...)
}

type channelFake struct {
	published [][]byte
	topic     string
	err       error
}

func (*channelFake) Subscribe(string, func(string, []byte)) error { return nil }
func (*channelFake) Close() error                                 { return nil }

func (c *channelFake) Publish(topic string, payload []byte) error {
	c.topic = topic
	c.published = append(c.published, bytes.Clone(payload))
	return c.err
}

type objectStoreFake struct {
	calls       []string
	statErr     error
	putErr      error
	getErr      error
	putURL      string
	getURL      string
	putHeaders  map[string]string
	lastPutKey  string
	lastGetKey  string
	lastPutTTL  time.Duration
	lastGetTTL  time.Duration
	lastPutType string
	statInfo    objectstore.ObjectInfo
}

func (s *objectStoreFake) PresignPut(_ context.Context, key, contentType string, expiry time.Duration) (string, map[string]string, error) {
	s.calls = append(s.calls, "PresignPut")
	s.lastPutKey, s.lastPutType, s.lastPutTTL = key, contentType, expiry
	return s.putURL, s.putHeaders, s.putErr
}

func (s *objectStoreFake) PresignGet(_ context.Context, key string, expiry time.Duration) (string, error) {
	s.calls = append(s.calls, "PresignGet")
	s.lastGetKey, s.lastGetTTL = key, expiry
	return s.getURL, s.getErr
}

func (s *objectStoreFake) Stat(_ context.Context, key string) (objectstore.ObjectInfo, error) {
	s.calls = append(s.calls, "Stat")
	if key == "" {
		return objectstore.ObjectInfo{}, objectstore.ErrInvalidArgument
	}
	return s.statInfo, s.statErr
}

func newTestCloud(t *testing.T, repo binding.Repository, ch channel.Channel, objects objectstore.ObjectStore) *Cloud {
	t.Helper()
	cloud, err := New(repo, ch, objects, Config{
		DefaultPresignTTL: 15 * time.Minute,
		MaxPresignTTL:     60 * time.Minute,
	})
	if err != nil {
		t.Fatal(err)
	}
	cloud.now = func() time.Time { return time.Date(2026, 10, 31, 12, 0, 0, 0, time.UTC) }
	return cloud
}

func TestCoreRejectsMissingOwnerBeforeRepository(t *testing.T) {
	repo := newRepositoryFake()
	cloud := newTestCloud(t, repo, &channelFake{}, &objectStoreFake{})

	if _, err := cloud.RegisterDevice(t.Context(), " \t ", "dev-a"); !errors.Is(err, ErrUnauthenticated) {
		t.Fatalf("RegisterDevice error = %v, want unauthenticated", err)
	}
	if _, err := cloud.ListApps(t.Context(), ""); !errors.Is(err, ErrUnauthenticated) {
		t.Fatalf("ListApps error = %v, want unauthenticated", err)
	}
	if _, err := cloud.PresignDownload(t.Context(), "", "owners/key", 0); !errors.Is(err, ErrUnauthenticated) {
		t.Fatalf("PresignDownload error = %v, want unauthenticated", err)
	}
	if calls := repo.callSnapshot(); len(calls) != 0 {
		t.Fatalf("repository unexpectedly called: %v", calls)
	}
}

func TestCoreValidatesResourceAndGrantIDs(t *testing.T) {
	repo := newRepositoryFake()
	cloud := newTestCloud(t, repo, &channelFake{}, &objectStoreFake{})

	if _, err := cloud.RegisterApp(t.Context(), "owner", "bad/id"); !errors.Is(err, ErrInvalidArgument) {
		t.Fatalf("RegisterApp error = %v, want invalid_argument", err)
	}
	if _, err := cloud.PutGrant(t.Context(), "owner", binding.Grant{
		AppID: "app-a", DeviceID: "dev-a",
	}); !errors.Is(err, ErrInvalidArgument) {
		t.Fatalf("all-false grant error = %v, want invalid_argument", err)
	}
	if _, err := cloud.GetGrant(t.Context(), "owner", "app-a", ""); !errors.Is(err, ErrInvalidArgument) {
		t.Fatalf("GetGrant error = %v, want invalid_argument", err)
	}
}

func TestCorePreservesOpaqueOwnerAndIsolatesResources(t *testing.T) {
	repo := newRepositoryFake()
	cloud := newTestCloud(t, repo, &channelFake{}, &objectStoreFake{})
	owner := "Owner/Opaque=42"

	device, err := cloud.RegisterDevice(t.Context(), owner, "dev-a")
	if err != nil {
		t.Fatal(err)
	}
	if device.OwnershipRef != owner {
		t.Fatalf("ownership ref = %q, want exact opaque value %q", device.OwnershipRef, owner)
	}
	if _, err := cloud.GetDevice(t.Context(), "owner/other", "dev-a"); !errors.Is(err, ErrNotFound) {
		t.Fatalf("cross-owner GetDevice error = %v, want not_found", err)
	}
	devices, err := cloud.ListDevices(t.Context(), owner)
	if err != nil {
		t.Fatal(err)
	}
	if len(devices) != 1 || devices[0].ID != "dev-a" {
		t.Fatalf("owner list = %+v", devices)
	}
	other, err := cloud.ListDevices(t.Context(), "owner/other")
	if err != nil {
		t.Fatal(err)
	}
	if len(other) != 0 {
		t.Fatalf("cross-owner list = %+v, want empty", other)
	}
}

func TestCoreGrantPutReplacesBothDirectionsIdempotently(t *testing.T) {
	repo := newRepositoryFake()
	cloud := newTestCloud(t, repo, &channelFake{}, &objectStoreFake{})
	owner := "owner-a"
	if _, err := cloud.RegisterApp(t.Context(), owner, "app-a"); err != nil {
		t.Fatal(err)
	}
	if _, err := cloud.RegisterDevice(t.Context(), owner, "dev-a"); err != nil {
		t.Fatal(err)
	}

	first, err := cloud.PutGrant(t.Context(), owner, binding.Grant{
		AppID: "app-a", DeviceID: "dev-a", AppToDevice: true,
	})
	if err != nil {
		t.Fatal(err)
	}
	if !first.AppToDevice || first.DeviceToApp {
		t.Fatalf("first grant directions = %+v", first)
	}
	second, err := cloud.PutGrant(t.Context(), owner, binding.Grant{
		AppID: "app-a", DeviceID: "dev-a", DeviceToApp: true,
	})
	if err != nil {
		t.Fatal(err)
	}
	if second.AppToDevice || !second.DeviceToApp {
		t.Fatalf("replacement did not replace both directions: %+v", second)
	}
	if second.CreatedAt != first.CreatedAt {
		t.Fatalf("upsert created_at changed from %d to %d", first.CreatedAt, second.CreatedAt)
	}
	var count int
	for key := range repo.grants {
		if strings.HasPrefix(key, owner+"\x00") {
			count++
		}
	}
	if count != 1 {
		t.Fatalf("stored %d grant rows, want 1", count)
	}
}

func TestCoreRelayUsesTopicPrincipalAndRawBytes(t *testing.T) {
	repo := newRepositoryFake()
	ch := &channelFake{}
	cloud := newTestCloud(t, repo, ch, &objectStoreFake{})
	owner := "owner-a"
	if _, err := cloud.RegisterApp(t.Context(), owner, "app-a"); err != nil {
		t.Fatal(err)
	}
	if _, err := cloud.RegisterDevice(t.Context(), owner, "dev-a"); err != nil {
		t.Fatal(err)
	}
	if _, err := cloud.PutGrant(t.Context(), owner, binding.Grant{
		AppID: "app-a", DeviceID: "dev-a", AppToDevice: true,
	}); err != nil {
		t.Fatal(err)
	}

	raw := []byte("{\n  \"source\":{\"role\":\"client\",\"id\":\"app-a\"},\n  \"target\":{\"role\":\"device\",\"id\":\"dev-a\"},\n  \"kind\":\"event\",\n  \"payload\":{\"method\":\"unknown.method\",\"spacing\": [1,  2]}\n}")
	if err := cloud.HandleMQTTIngress(t.Context(), "app/app-a/send", raw); err != nil {
		t.Fatal(err)
	}
	if ch.topic != "iot/dev-a/down" || len(ch.published) != 1 || !bytes.Equal(ch.published[0], raw) {
		t.Fatalf("relay output topic=%q payload=%q", ch.topic, ch.published)
	}
}

func TestCoreRelayRejectsSourceSpoofAndMissingGrant(t *testing.T) {
	repo := newRepositoryFake()
	ch := &channelFake{}
	cloud := newTestCloud(t, repo, ch, &objectStoreFake{})
	owner := "owner-a"
	if _, err := cloud.RegisterApp(t.Context(), owner, "app-a"); err != nil {
		t.Fatal(err)
	}
	if _, err := cloud.RegisterDevice(t.Context(), owner, "dev-a"); err != nil {
		t.Fatal(err)
	}

	spoof := []byte(`{"source":{"role":"client","id":"app-b"},"target":{"role":"device","id":"dev-a"},"kind":"event","payload":{}}`)
	if err := cloud.HandleMQTTIngress(t.Context(), "app/app-a/send", spoof); !errors.Is(err, ErrInvalidArgument) {
		t.Fatalf("source spoof error = %v, want invalid_argument", err)
	}
	unsigned := []byte(`{"source":{"role":"client","id":"app-a"},"target":{"role":"device","id":"dev-a"},"kind":"event","payload":{}}`)
	if err := cloud.HandleMQTTIngress(t.Context(), "app/app-a/send", unsigned); !errors.Is(err, ErrForbidden) {
		t.Fatalf("no-grant error = %v, want forbidden", err)
	}
	if len(ch.published) != 0 {
		t.Fatalf("denied frames published: %d", len(ch.published))
	}
}

func TestPresignTTLDefaultsBoundsAndExpiry(t *testing.T) {
	repo := newRepositoryFake()
	objects := &objectStoreFake{putURL: "https://s3.example/upload", putHeaders: map[string]string{"Content-Type": "image/png"}}
	cloud := newTestCloud(t, repo, &channelFake{}, objects)

	upload, err := cloud.PresignUpload(t.Context(), "owner-a", "image/png", 0)
	if err != nil {
		t.Fatal(err)
	}
	if objects.lastPutTTL != 15*time.Minute {
		t.Fatalf("default TTL = %v, want 15m", objects.lastPutTTL)
	}
	if want := time.Date(2026, 10, 31, 12, 15, 0, 0, time.UTC); !upload.ExpiresAt.Equal(want) {
		t.Fatalf("expires_at = %v, want %v", upload.ExpiresAt, want)
	}
	if _, err := cloud.PresignUpload(t.Context(), "owner-a", "image/png", 60*time.Minute); err != nil {
		t.Fatalf("max TTL rejected: %v", err)
	}
	if _, err := cloud.PresignUpload(t.Context(), "owner-a", "image/png", -time.Second); !errors.Is(err, ErrInvalidArgument) {
		t.Fatalf("negative TTL error = %v", err)
	}
	if _, err := cloud.PresignUpload(t.Context(), "owner-a", "image/png", 60*time.Minute+time.Nanosecond); !errors.Is(err, ErrInvalidArgument) {
		t.Fatalf("oversized TTL error = %v", err)
	}
}

func TestPresignUploadGeneratesOwnerScopedOpaqueKey(t *testing.T) {
	repo := newRepositoryFake()
	objects := &objectStoreFake{
		putURL:     "https://s3.example/upload",
		putHeaders: map[string]string{"Content-Type": "text/plain; charset=utf-8"},
	}
	cloud := newTestCloud(t, repo, &channelFake{}, objects)
	cloud.random = bytes.NewReader(make([]byte, 16))
	owner := "Owner/With Spaces"

	upload, err := cloud.PresignUpload(t.Context(), owner, "text/plain; charset=utf-8", 0)
	if err != nil {
		t.Fatal(err)
	}
	sum := sha256.Sum256([]byte(owner))
	want := "owners/" + hex.EncodeToString(sum[:]) + "/" + strings.Repeat("0", 32)
	if upload.ObjectKey != want {
		t.Fatalf("object key = %q, want %q", upload.ObjectKey, want)
	}
	if strings.Contains(upload.ObjectKey, owner) || strings.Contains(upload.ObjectKey, "filename") {
		t.Fatalf("object key exposes owner or user-controlled name: %q", upload.ObjectKey)
	}
	if objects.lastPutType != "text/plain; charset=utf-8" {
		t.Fatalf("content type = %q", objects.lastPutType)
	}
	if upload.Method != "PUT" || upload.Headers["Content-Type"] != "text/plain; charset=utf-8" {
		t.Fatalf("upload response = %+v", upload)
	}
}

func TestPresignDownloadChecksOwnershipBeforeStatAndSigning(t *testing.T) {
	repo := newRepositoryFake()
	objects := &objectStoreFake{getURL: "https://s3.example/download"}
	cloud := newTestCloud(t, repo, &channelFake{}, objects)

	if _, err := cloud.PresignDownload(t.Context(), "owner-a", "owners/key", 0); !errors.Is(err, ErrNotFound) {
		t.Fatalf("unowned key error = %v, want not_found", err)
	}
	if calls := objects.calls; len(calls) != 0 {
		t.Fatalf("object store called before ownership check: %v", calls)
	}

	if _, err := repo.CreateFileObject(t.Context(), binding.FileObject{
		ObjectKey: "owners/key", OwnershipRef: "owner-a", ContentType: "text/plain",
	}); err != nil {
		t.Fatal(err)
	}
	objects.statErr = objectstore.ErrNotFound
	if _, err := cloud.PresignDownload(t.Context(), "owner-a", "owners/key", 0); !errors.Is(err, ErrNotFound) {
		t.Fatalf("missing object error = %v, want not_found", err)
	}
	if got := strings.Join(objects.calls, ","); got != "Stat" {
		t.Fatalf("object store calls = %q, want ownership DB -> Stat", got)
	}

	objects.calls = nil
	objects.statErr = nil
	download, err := cloud.PresignDownload(t.Context(), "owner-a", "owners/key", 0)
	if err != nil {
		t.Fatal(err)
	}
	if got := strings.Join(objects.calls, ","); got != "Stat,PresignGet" {
		t.Fatalf("object store calls = %q, want Stat,PresignGet", got)
	}
	if download.Method != "GET" || download.URL != objects.getURL {
		t.Fatalf("download response = %+v", download)
	}
}

func TestCoreMapsRepositoryFailuresWithoutChangingCategory(t *testing.T) {
	repo := newRepositoryFake()
	repo.createFileObjectErr = errors.New("repository sentinel failure")
	cloud := newTestCloud(t, repo, &channelFake{}, &objectStoreFake{})

	_, err := cloud.PresignUpload(t.Context(), "owner-a", "text/plain", 0)
	if !errors.Is(err, ErrUnavailable) {
		t.Fatalf("storage error = %v, want unavailable", err)
	}
	if code := CodeOf(err); code != CodeUnavailable {
		t.Fatalf("code = %q, want unavailable", code)
	}
}

func TestNewRejectsInvalidPresignConfiguration(t *testing.T) {
	tests := []Config{
		{DefaultPresignTTL: 61 * time.Minute, MaxPresignTTL: 60 * time.Minute},
		{DefaultPresignTTL: 15 * time.Minute, MaxPresignTTL: 61 * time.Minute},
		{DefaultPresignTTL: 30 * time.Minute, MaxPresignTTL: 15 * time.Minute},
	}
	for i, cfg := range tests {
		t.Run(fmt.Sprint(i), func(t *testing.T) {
			if _, err := New(newRepositoryFake(), &channelFake{}, &objectStoreFake{}, cfg); !errors.Is(err, ErrInvalidArgument) {
				t.Fatalf("New error = %v, want invalid_argument", err)
			}
		})
	}
}
