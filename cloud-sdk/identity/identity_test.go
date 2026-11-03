package identity

import (
	"context"
	"errors"
	"net/http"
	"testing"
)

func TestTrustedHeaderAuthenticatorPreservesOpaqueValue(t *testing.T) {
	headers := make(http.Header)
	headers.Add(OwnerHeader, "Owner/Opaque=42")
	owner, err := (TrustedHeaderAuthenticator{}).Authenticate(context.Background(), headers)
	if err != nil {
		t.Fatal(err)
	}
	if owner != "Owner/Opaque=42" {
		t.Fatalf("owner = %q, want exact opaque value", owner)
	}
}

func TestTrustedHeaderAuthenticatorRejectsMissingEmptyAndAmbiguousValues(t *testing.T) {
	tests := []struct {
		name   string
		values []string
	}{
		{name: "missing"},
		{name: "empty", values: []string{""}},
		{name: "whitespace", values: []string{"  "}},
		{name: "multiple", values: []string{"owner-a", "owner-b"}},
		{name: "control", values: []string{"owner\x00a"}},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			headers := make(http.Header)
			for _, value := range tt.values {
				headers.Add(OwnerHeader, value)
			}
			_, err := (TrustedHeaderAuthenticator{}).Authenticate(context.Background(), headers)
			if !errors.Is(err, ErrUnauthenticated) {
				t.Fatalf("error = %v, want ErrUnauthenticated", err)
			}
		})
	}
}
