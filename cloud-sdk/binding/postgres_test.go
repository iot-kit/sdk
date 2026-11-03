package binding

import (
	"strings"
	"testing"
)

// Authentication material belongs to the upstream trust boundary. This guard
// fails if a future schema accidentally starts persisting credentials.
func TestPostgresSchemaContainsNoAuthenticationSecrets(t *testing.T) {
	schema := strings.ToLower(strings.Join(schemaStatements, "\n"))
	for _, forbidden := range []string{
		"token",
		"password",
		"secret",
		"credential",
		"authorization",
	} {
		if strings.Contains(schema, forbidden) {
			t.Fatalf("PostgreSQL schema contains forbidden authentication field %q", forbidden)
		}
	}
}
