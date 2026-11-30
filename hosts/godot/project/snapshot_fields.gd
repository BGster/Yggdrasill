# 生成物，勿手改：cargo run -q --example snapshot_fields -p ygg-sim -- hosts/godot/project/snapshot_fields.gd
# 布局定义在 crates/ygg-sim/src/{canonical,snapshot}.rs。
const MAGIC: Array[int] = [89, 71, 71, 83, 73, 77, 0, 1]
const FMT_VERSION := 2
const FLAGS := 0
const FIXED := {
	"tick": 8,
	"nextEntity": 8,
	"count": 4,
	"compNameLen": 2,
	"compType": 1,
	"compFracBits": 1,
	"resPair": 16,
	"rngSeed": 8,
	"rngWords": 16,
	"archCompCount": 2,
	"archCompIdx": 2,
	"archRows": 4,
	"entityId": 8,
	"bytesLen": 4,
}
const TYPE_TAG := { "number": 1, "string": 2, "boolean": 3, "ref": 4, "tag": 5, "f64Bits": 6 }
const COLUMN := {
	1: {"fixed": 8},
	2: {"fixed": 0, "lenPrefix": 4},
	3: {"fixed": 1},
	4: {"fixed": 8},
	5: {"fixed": 0},
	6: {"fixed": 8},
}
