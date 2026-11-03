package httpfacade

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"

	"github.com/iot-kit/sdk/cloud-sdk/binding"
	"github.com/iot-kit/sdk/cloud-sdk/core"
	"github.com/iot-kit/sdk/cloud-sdk/identity"
)

// serviceFake records every Cloud_Core call and returns scripted results so the
// facade's transport mapping can be asserted without real persistence.
type serviceFake struct {
	calls []string

	lastOwner  string
	registered binding.Device
	app        binding.App
	grant      binding.Grant
	upload     core.PresignedUpload
	download   core.PresignedDownload

	err error
}

func (f *serviceFake) record(name, owner string) {
	f.calls = append(f.calls, name)
	f.lastOwner = owner
}

func (f *serviceFake) RegisterDevice(_ context.Context, owner, _ string) (binding.Device, error) {
	f.record("RegisterDevice", owner)
	return f.registered, f.err
}

func (f *serviceFake) GetDevice(_ context.Context, owner, _ string) (binding.Device, error) {
	f.record("GetDevice", owner)
	return f.registered, f.err
}

func (f *serviceFake) ListDevices(_ context.Context, owner string) ([]binding.Device, error) {
	f.record("ListDevices", owner)
	return []binding.Device{f.registered}, f.err
}

func (f *serviceFake) RegisterApp(_ context.Context, owner, _ string) (binding.App, error) {
	f.record("RegisterApp", owner)
	return f.app, f.err
}

func (f *serviceFake) GetApp(_ context.Context, owner, _ string) (binding.App, error) {
	f.record("GetApp", owner)
	return f.app, f.err
}

func (f *serviceFake) ListApps(_ context.Context, owner string) ([]binding.App, error) {
	f.record("ListApps", owner)
	return []binding.App{f.app}, f.err
}

func (f *serviceFake) PutGrant(_ context.Context, owner string, _ binding.Grant) (binding.Grant, error) {
	f.record("PutGrant", owner)
	return f.grant, f.err
}

func (f *serviceFake) GetGrant(_ context.Context, owner, _, _ string) (binding.Grant, error) {
	f.record("GetGrant", owner)
	return f.grant, f.err
}

func (f *serviceFake) RevokeGrant(_ context.Context, owner, _, _ string) error {
	f.record("RevokeGrant", owner)
	return f.err
}

func (f *serviceFake) HandleMQTTIngress(_ context.Context, _ string, _ []byte) error {
	f.record("HandleMQTTIngress", "")
	return f.err
}

func (f *serviceFake) RelayAsApp(_ context.Context, owner, _ string, _ []byte) error {
	f.record("RelayAsApp", owner)
	return f.err
}

func (f *serviceFake) PresignUpload(_ context.Context, owner, _ string, _ time.Duration) (core.PresignedUpload, error) {
	f.record("PresignUpload", owner)
	return f.upload, f.err
}

func (f *serviceFake) PresignDownload(_ context.Context, owner, _ string, _ time.Duration) (core.PresignedDownload, error) {
	f.record("PresignDownload", owner)
	return f.download, f.err
}

func newRequest(method, target, owner string, body any) *http.Request {
	var reader *bytes.Reader
	if body != nil {
		raw, _ := json.Marshal(body)
		reader = bytes.NewReader(raw)
	} else {
		reader = bytes.NewReader(nil)
	}
	req := httptest.NewRequest(method, target, reader)
	if body != nil {
		req.Header.Set("Content-Type", "application/json")
	}
	if owner != "" {
		req.Header.Set(identity.OwnerHeader, owner)
	}
	return req
}

func TestRegisterDeviceReturns201AndDelegatesOnce(t *testing.T) {
	svc := &serviceFake{registered: binding.Device{ID: "dev-a", Status: binding.StatusActive}}
	h := New(svc, identity.TrustedHeaderAuthenticator{})

	rec := httptest.NewRecorder()
	h.ServeHTTP(rec, newRequest(http.MethodPost, "/v1/devices", "owner-a", map[string]string{"device_id": "dev-a"}))

	if rec.Code != http.StatusCreated {
		t.Fatalf("status = %d, want 201", rec.Code)
	}
	if len(svc.calls) != 1 || svc.calls[0] != "RegisterDevice" {
		t.Fatalf("calls = %v, want single RegisterDevice", svc.calls)
	}
	if svc.lastOwner != "owner-a" {
		t.Fatalf("owner = %q, want owner-a", svc.lastOwner)
	}
}

func TestMissingOwnerHeaderMapsTo401(t *testing.T) {
	svc := &serviceFake{}
	h := New(svc, identity.TrustedHeaderAuthenticator{})

	rec := httptest.NewRecorder()
	h.ServeHTTP(rec, newRequest(http.MethodPost, "/v1/devices", "", map[string]string{"device_id": "dev-a"}))

	if rec.Code != http.StatusUnauthorized {
		t.Fatalf("status = %d, want 401", rec.Code)
	}
	if len(svc.calls) != 0 {
		t.Fatalf("core was called on unauthenticated request: %v", svc.calls)
	}
	assertErrorCode(t, rec, string(core.CodeUnauthenticated))
}

func TestCoreErrorCodesMapToHTTPStatus(t *testing.T) {
	cases := []struct {
		code   core.ErrorCode
		status int
	}{
		{core.CodeInvalidArgument, http.StatusBadRequest},
		{core.CodeForbidden, http.StatusForbidden},
		{core.CodeNotFound, http.StatusNotFound},
		{core.CodeConflict, http.StatusConflict},
		{core.CodeUnavailable, http.StatusServiceUnavailable},
	}
	for _, tc := range cases {
		t.Run(string(tc.code), func(t *testing.T) {
			svc := &serviceFake{err: &core.Error{Code: tc.code}}
			h := New(svc, identity.TrustedHeaderAuthenticator{})
			rec := httptest.NewRecorder()
			h.ServeHTTP(rec, newRequest(http.MethodPost, "/v1/apps", "owner-a", map[string]string{"app_id": "app-a"}))
			if rec.Code != tc.status {
				t.Fatalf("code %s -> status %d, want %d", tc.code, rec.Code, tc.status)
			}
			assertErrorCode(t, rec, string(tc.code))
		})
	}
}

func TestPutGrantReturns200AndRevokeReturns204(t *testing.T) {
	svc := &serviceFake{grant: binding.Grant{AppID: "app-a", DeviceID: "dev-a", AppToDevice: true}}
	h := New(svc, identity.TrustedHeaderAuthenticator{})

	rec := httptest.NewRecorder()
	h.ServeHTTP(rec, newRequest(http.MethodPut, "/v1/grants/app-a/dev-a", "owner-a",
		map[string]bool{"app_to_device": true}))
	if rec.Code != http.StatusOK {
		t.Fatalf("put grant status = %d, want 200", rec.Code)
	}

	rec = httptest.NewRecorder()
	h.ServeHTTP(rec, newRequest(http.MethodDelete, "/v1/grants/app-a/dev-a", "owner-a", nil))
	if rec.Code != http.StatusNoContent {
		t.Fatalf("revoke status = %d, want 204", rec.Code)
	}
}

func TestDecodeRejectsNonJSONAndUnknownFields(t *testing.T) {
	svc := &serviceFake{}
	h := New(svc, identity.TrustedHeaderAuthenticator{})

	// 非 JSON content-type
	req := httptest.NewRequest(http.MethodPost, "/v1/devices", bytes.NewReader([]byte("device_id=dev-a")))
	req.Header.Set("Content-Type", "text/plain")
	req.Header.Set(identity.OwnerHeader, "owner-a")
	rec := httptest.NewRecorder()
	h.ServeHTTP(rec, req)
	if rec.Code != http.StatusBadRequest {
		t.Fatalf("non-json status = %d, want 400", rec.Code)
	}

	// 未知字段（如试图覆盖 owner）被 DisallowUnknownFields 拒绝
	rec = httptest.NewRecorder()
	h.ServeHTTP(rec, newRequest(http.MethodPost, "/v1/devices", "owner-a",
		map[string]string{"device_id": "dev-a", "owner_id": "owner-evil"}))
	if rec.Code != http.StatusBadRequest {
		t.Fatalf("unknown field status = %d, want 400", rec.Code)
	}
	if len(svc.calls) != 0 {
		t.Fatalf("core called on malformed body: %v", svc.calls)
	}
}

func TestOwnerContextCannotComeFromQueryOrPath(t *testing.T) {
	svc := &serviceFake{registered: binding.Device{ID: "dev-a", Status: binding.StatusActive}}
	h := New(svc, identity.TrustedHeaderAuthenticator{})

	rec := httptest.NewRecorder()
	req := newRequest(
		http.MethodGet,
		"/v1/devices/dev-a?owner_id=owner-from-query",
		"owner-from-header",
		nil,
	)
	h.ServeHTTP(rec, req)

	if rec.Code != http.StatusOK {
		t.Fatalf("status = %d, want 200: %s", rec.Code, rec.Body.String())
	}
	if svc.lastOwner != "owner-from-header" {
		t.Fatalf("owner = %q, query or path overrode trusted header", svc.lastOwner)
	}
}

func TestInternalErrorsAreNotExposed(t *testing.T) {
	const secretSentinel = "repository internal sentinel"
	svc := &serviceFake{err: errors.New(secretSentinel)}
	h := New(svc, identity.TrustedHeaderAuthenticator{})

	rec := httptest.NewRecorder()
	h.ServeHTTP(rec, newRequest(
		http.MethodPost,
		"/v1/devices",
		"owner-a",
		map[string]string{"device_id": "dev-a"},
	))

	if rec.Code != http.StatusServiceUnavailable {
		t.Fatalf("status = %d, want 503", rec.Code)
	}
	if strings.Contains(rec.Body.String(), secretSentinel) {
		t.Fatalf("internal error leaked: %s", rec.Body.String())
	}
	assertErrorCode(t, rec, string(core.CodeUnavailable))
}

func TestHealthzNoOwnerRequired(t *testing.T) {
	svc := &serviceFake{}
	h := New(svc, identity.TrustedHeaderAuthenticator{})
	rec := httptest.NewRecorder()
	h.ServeHTTP(rec, httptest.NewRequest(http.MethodGet, "/healthz", nil))
	if rec.Code != http.StatusOK {
		t.Fatalf("healthz status = %d, want 200", rec.Code)
	}
	if len(svc.calls) != 0 {
		t.Fatalf("healthz touched core: %v", svc.calls)
	}
}

func assertErrorCode(t *testing.T, rec *httptest.ResponseRecorder, want string) {
	t.Helper()
	var body struct {
		Error struct {
			Code string `json:"code"`
		} `json:"error"`
	}
	if err := json.Unmarshal(rec.Body.Bytes(), &body); err != nil {
		t.Fatalf("decode error body: %v (%s)", err, rec.Body.String())
	}
	if body.Error.Code != want {
		t.Fatalf("error code = %q, want %q", body.Error.Code, want)
	}
}

// 确保 serviceFake 实现了完整 core.Service 接口。
var _ core.Service = (*serviceFake)(nil)
