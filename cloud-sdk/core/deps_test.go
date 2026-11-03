package core_test

import (
	"go/build"
	"path/filepath"
	"runtime"
	"strings"
	"testing"
)

// 架构守卫：壳薄核重的依赖倒置在编译期可验。
//   - 两个 facade 只能依赖 Cloud_Core 暴露的能力，不得直接 import PostgreSQL、
//     Paho 或 AWS SDK 具体实现（spec-04 需求 1.3 / design §12.5）。约束落在"直接
//     import"：facade 经 core 间接触达这些 SDK 是必然的、也是正确的，被禁的是
//     facade 自己绕过 core 去抓具体基础设施。
//   - Cloud_Core 不得直接 import HTTP/MCP facade 或 MCP SDK（需求 1.4）。

const modulePath = "github.com/iot-kit/sdk/cloud-sdk"

var forbiddenInFacade = []string{
	"github.com/jackc/pgx",
	"github.com/eclipse/paho.mqtt.golang",
	"github.com/aws/aws-sdk-go-v2",
}

var forbiddenInCore = []string{
	"github.com/modelcontextprotocol/go-sdk",
	modulePath + "/facade/http",
	modulePath + "/facade/mcp",
}

func TestFacadesDoNotImportConcreteInfrastructure(t *testing.T) {
	for _, pkg := range []string{"facade/http", "facade/mcp"} {
		imports := directImports(t, pkg)
		for _, banned := range forbiddenInFacade {
			if matchesPrefix(imports, banned) {
				t.Errorf("%s directly imports forbidden %s", pkg, banned)
			}
		}
	}
}

func TestCoreDoesNotImportFacadesOrMCPSDK(t *testing.T) {
	imports := directImports(t, "core")
	for _, banned := range forbiddenInCore {
		if matchesPrefix(imports, banned) {
			t.Errorf("core directly imports forbidden %s", banned)
		}
	}
}

func matchesPrefix(imports []string, prefix string) bool {
	for _, imp := range imports {
		if imp == prefix || strings.HasPrefix(imp, prefix+"/") {
			return true
		}
	}
	return false
}

// directImports 收集某包（相对模块根的子目录）的直接 import，含测试文件外的
// 生产源码 import。
func directImports(t *testing.T, relPkg string) []string {
	t.Helper()
	dir := filepath.Join(moduleRoot(t), relPkg)
	pkg, err := build.Default.ImportDir(dir, 0)
	if err != nil {
		t.Fatalf("import %s: %v", relPkg, err)
	}
	return pkg.Imports
}

func moduleRoot(t *testing.T) string {
	t.Helper()
	_, thisFile, _, ok := runtime.Caller(0)
	if !ok {
		t.Fatal("cannot resolve caller for module root")
	}
	// 本文件位于 <root>/core/deps_test.go。
	return filepath.Dir(filepath.Dir(thisFile))
}
