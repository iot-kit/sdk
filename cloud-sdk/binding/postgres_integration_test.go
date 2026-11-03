package binding

import (
	"context"
	"errors"
	"os"
	"testing"
)

func openPostgresTestRepository(t *testing.T) *PostgresRepository {
	t.Helper()
	dsn := os.Getenv("IOT_TEST_DATABASE_URL")
	if dsn == "" {
		t.Skip("IOT_TEST_DATABASE_URL is not set; PostgreSQL integration requires docker environment")
	}
	repo, err := OpenPostgres(context.Background(), dsn)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = repo.Close() })
	if _, err := repo.pool.Exec(context.Background(), `TRUNCATE file_objects, app_device_grants, apps, devices`); err != nil {
		t.Fatal(err)
	}
	repo.now = func() int64 { return 1000 }
	return repo
}

func seedPostgresResources(t *testing.T, repo *PostgresRepository, appOwner, deviceOwner string, appStatus, deviceStatus Status) {
	t.Helper()
	ctx := context.Background()
	if _, err := repo.CreateApp(ctx, App{ID: "app-a", OwnershipRef: appOwner, Status: appStatus}); err != nil {
		t.Fatal(err)
	}
	if _, err := repo.CreateDevice(ctx, Device{ID: "dev-a", OwnershipRef: deviceOwner, Status: deviceStatus}); err != nil {
		t.Fatal(err)
	}
}

func TestPostgresResourceAndGrantLifecycle(t *testing.T) {
	repo := openPostgresTestRepository(t)
	ctx := context.Background()
	seedPostgresResources(t, repo, "owner-a", "owner-a", StatusActive, StatusActive)

	if _, err := repo.CreateDevice(ctx, Device{ID: "dev-a", OwnershipRef: "owner-a", Status: StatusActive}); !errors.Is(err, ErrExists) {
		t.Fatalf("duplicate device error = %v, want ErrExists", err)
	}
	if _, err := repo.GetDevice(ctx, "owner-b", "dev-a"); !errors.Is(err, ErrNotFound) {
		t.Fatalf("cross-owner get error = %v, want ErrNotFound", err)
	}

	grant, err := repo.PutGrant(ctx, "owner-a", Grant{AppID: "app-a", DeviceID: "dev-a", AppToDevice: true})
	if err != nil {
		t.Fatal(err)
	}
	if !grant.AppToDevice || grant.DeviceToApp {
		t.Fatalf("unexpected grant: %+v", grant)
	}
	if _, err := repo.PutGrant(ctx, "owner-a", Grant{AppID: "app-a", DeviceID: "dev-a", DeviceToApp: true}); err != nil {
		t.Fatal(err)
	}
	if err := repo.DeleteGrant(ctx, "owner-a", "app-a", "dev-a"); err != nil {
		t.Fatal(err)
	}
	if _, err := repo.GetGrant(ctx, "owner-a", "app-a", "dev-a"); !errors.Is(err, ErrNotFound) {
		t.Fatalf("grant after revoke error = %v, want ErrNotFound", err)
	}
}

func TestPostgresOwnerIsolationAndRelayDirections(t *testing.T) {
	repo := openPostgresTestRepository(t)
	ctx := context.Background()
	seedPostgresResources(t, repo, "owner-a", "owner-a", StatusActive, StatusActive)
	if _, err := repo.PutGrant(ctx, "owner-a", Grant{
		AppID: "app-a", DeviceID: "dev-a", AppToDevice: true, DeviceToApp: true,
	}); err != nil {
		t.Fatal(err)
	}
	app := Principal{Kind: ResourceApp, ID: "app-a"}
	device := Principal{Kind: ResourceDevice, ID: "dev-a"}
	if err := repo.AuthorizeRelay(ctx, app, device); err != nil {
		t.Fatal(err)
	}
	if err := repo.AuthorizeRelay(ctx, device, app); err != nil {
		t.Fatal(err)
	}
	if _, err := repo.GetApp(ctx, "owner-b", "app-a"); !errors.Is(err, ErrNotFound) {
		t.Fatalf("cross-owner app error = %v, want ErrNotFound", err)
	}
	if _, err := repo.GetGrant(ctx, "owner-b", "app-a", "dev-a"); !errors.Is(err, ErrNotFound) {
		t.Fatalf("cross-owner grant error = %v, want ErrNotFound", err)
	}
}

func TestPostgresPutGrantRejectsCrossOwnerAndDisabledResources(t *testing.T) {
	repo := openPostgresTestRepository(t)
	ctx := context.Background()

	createApp := func(id, owner string, status Status) {
		t.Helper()
		if _, err := repo.CreateApp(ctx, App{ID: id, OwnershipRef: owner, Status: status}); err != nil {
			t.Fatal(err)
		}
	}
	createDevice := func(id, owner string, status Status) {
		t.Helper()
		if _, err := repo.CreateDevice(ctx, Device{ID: id, OwnershipRef: owner, Status: status}); err != nil {
			t.Fatal(err)
		}
	}

	createApp("app-cross", "owner-a", StatusActive)
	createDevice("dev-cross", "owner-b", StatusActive)
	if _, err := repo.PutGrant(ctx, "owner-a", Grant{
		AppID: "app-cross", DeviceID: "dev-cross", AppToDevice: true,
	}); !errors.Is(err, ErrNotFound) {
		t.Fatalf("cross-owner grant error = %v, want ErrNotFound", err)
	}

	createApp("app-disabled", "owner-a", StatusDisabled)
	createDevice("dev-disabled", "owner-a", StatusActive)
	if _, err := repo.PutGrant(ctx, "owner-a", Grant{
		AppID: "app-disabled", DeviceID: "dev-disabled", AppToDevice: true,
	}); !errors.Is(err, ErrForbidden) {
		t.Fatalf("disabled app grant error = %v, want ErrForbidden", err)
	}

	createApp("app-active", "owner-a", StatusActive)
	createDevice("dev-inactive", "owner-a", StatusDisabled)
	if _, err := repo.PutGrant(ctx, "owner-a", Grant{
		AppID: "app-active", DeviceID: "dev-inactive", DeviceToApp: true,
	}); !errors.Is(err, ErrForbidden) {
		t.Fatalf("disabled device grant error = %v, want ErrForbidden", err)
	}

	var count int
	if err := repo.pool.QueryRow(ctx, `SELECT COUNT(*) FROM app_device_grants`).Scan(&count); err != nil {
		t.Fatal(err)
	}
	if count != 0 {
		t.Fatalf("denied grants created %d rows", count)
	}
}

func TestPostgresGrantUpsertAndRevokeTakeEffectImmediately(t *testing.T) {
	repo := openPostgresTestRepository(t)
	ctx := context.Background()
	seedPostgresResources(t, repo, "owner-a", "owner-a", StatusActive, StatusActive)

	repo.now = func() int64 { return 1000 }
	first, err := repo.PutGrant(ctx, "owner-a", Grant{
		AppID: "app-a", DeviceID: "dev-a", AppToDevice: true,
	})
	if err != nil {
		t.Fatal(err)
	}
	repo.now = func() int64 { return 2000 }
	second, err := repo.PutGrant(ctx, "owner-a", Grant{
		AppID: "app-a", DeviceID: "dev-a", AppToDevice: true, DeviceToApp: true,
	})
	if err != nil {
		t.Fatal(err)
	}
	if second.CreatedAt != first.CreatedAt {
		t.Fatalf("upsert changed created_at from %d to %d", first.CreatedAt, second.CreatedAt)
	}
	if second.UpdatedAt != 2000 {
		t.Fatalf("upsert updated_at = %d, want 2000", second.UpdatedAt)
	}

	var count int
	if err := repo.pool.QueryRow(ctx, `
		SELECT COUNT(*) FROM app_device_grants
		WHERE app_id = 'app-a' AND device_id = 'dev-a'`).Scan(&count); err != nil {
		t.Fatal(err)
	}
	if count != 1 {
		t.Fatalf("upsert stored %d grant rows, want 1", count)
	}

	app := Principal{Kind: ResourceApp, ID: "app-a"}
	device := Principal{Kind: ResourceDevice, ID: "dev-a"}
	if err := repo.AuthorizeRelay(ctx, app, device); err != nil {
		t.Fatalf("app->device before revoke: %v", err)
	}
	if err := repo.AuthorizeRelay(ctx, device, app); err != nil {
		t.Fatalf("device->app before revoke: %v", err)
	}
	if err := repo.DeleteGrant(ctx, "owner-a", "app-a", "dev-a"); err != nil {
		t.Fatal(err)
	}
	if err := repo.AuthorizeRelay(ctx, app, device); !errors.Is(err, ErrForbidden) {
		t.Fatalf("app->device after revoke = %v, want ErrForbidden", err)
	}
	if err := repo.AuthorizeRelay(ctx, device, app); !errors.Is(err, ErrForbidden) {
		t.Fatalf("device->app after revoke = %v, want ErrForbidden", err)
	}
}

func TestPostgresFileOwnershipAndParametersCannotBeOverridden(t *testing.T) {
	repo := openPostgresTestRepository(t)
	ctx := context.Background()

	object, err := repo.CreateFileObject(ctx, FileObject{
		ObjectKey:    "owners/key-a",
		OwnershipRef: "owner-a",
		ContentType:  "text/plain",
	})
	if err != nil {
		t.Fatal(err)
	}
	if object.OwnershipRef != "owner-a" {
		t.Fatalf("ownership ref = %q", object.OwnershipRef)
	}
	if _, err := repo.GetFileObject(ctx, "owner-b", "owners/key-a"); !errors.Is(err, ErrNotFound) {
		t.Fatalf("cross-owner file lookup = %v, want ErrNotFound", err)
	}
	if _, err := repo.GetFileObject(ctx, "owner-a' OR '1'='1", "owners/key-a"); !errors.Is(err, ErrNotFound) {
		t.Fatalf("owner injection lookup = %v, want ErrNotFound", err)
	}
	if _, err := repo.GetFileObject(ctx, "owner-a", "owners/key-a' OR '1'='1"); !errors.Is(err, ErrNotFound) {
		t.Fatalf("key injection lookup = %v, want ErrNotFound", err)
	}
}

func TestPostgresForeignKeysEnabled(t *testing.T) {
	repo := openPostgresTestRepository(t)
	_, err := repo.pool.Exec(context.Background(), `
		INSERT INTO app_device_grants(app_id, device_id, app_to_device, device_to_app, created_at, updated_at)
		VALUES ('missing-app', 'missing-device', TRUE, FALSE, 1, 1)`)
	if err == nil {
		t.Fatal("foreign key insert unexpectedly succeeded")
	}
}
