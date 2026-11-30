extends Node
## 第二宿主：用 Godot 跑同一个包，证明 `ygg/1` 不绑浏览器。
##
## 两种模式：
##   `--golden=`   把 `packs/example/golden.json` 逐 tick 重跑（协议循环，无场景）；
##   `--scripted=` 建真场景（格子与单位都是节点），回放点击脚本并逐条比对 hash。
##
## 运行（headless）：
##   godot --headless --path hosts/godot/project -- \
##     --image=<abs>/hosts/h5/pack.image.js [--golden=<abs>/packs/example/golden.json]
##   godot --headless --path hosts/godot/project -- \
##     --image=<abs>/hosts/h5/pack.image.js --scripted=hosts/godot/test/clicks.txt

const SNAPSHOT := preload("res://snapshot_fields.gd")
const DEFAULT_SEED := 24301

var host: YggHost
var board: Control
var _pending := {}
var _last_hash := ""


func _ready() -> void:
	var image_path := _arg("--image=")
	if image_path == "":
		_fail("需要 --image=")
		return
	var image_json := _read_image(image_path)
	host = YggHost.new()
	if not host.open_image(image_json):
		_fail("开镜像失败：" + host.last_error())
		return

	var scripted := _arg("--scripted=")
	var golden_path := _arg("--golden=")
	if scripted != "":
		_run_scripted(scripted, _json(image_json))
	elif golden_path != "":
		_run_golden(golden_path)
	else:
		_fail("需要 --golden= 或 --scripted=")


## 零指纹 → `E_PACK` 回显真实 pack_hash → 对指纹 + 创世种子 → ready。
func _handshake(seed: int) -> Array:
	var bad := _frames(host.handle(JSON.stringify(_hello("0".repeat(64), 0))))
	if bad.size() != 1 or bad[0].get("type") != "error" or bad[0].get("code") != "E_PACK":
		_fail("零指纹握手期望 error/E_PACK，实际：" + str(bad))
		return []
	var digits := RegEx.create_from_string("[0-9a-f]{64}").search(str(bad[0].get("msg")))
	if digits == null:
		_fail("E_PACK 报文里没有 pack_hash")
		return []
	var ready := _frames(host.handle(JSON.stringify(_hello(digits.get_string(), seed))))
	if ready.size() != 1 or ready[0].get("type") != "ready":
		_fail("握手期望 ready，实际：" + str(ready))
		return []
	return ready


func _run_golden(golden_path: String) -> void:
	var golden: Dictionary = JSON.parse_string(FileAccess.get_file_as_string(golden_path))
	if golden == null:
		_fail("golden.json 不是合法 JSON")
		return
	var ready := _handshake(int(golden["seed"]))
	if ready.is_empty():
		return

	var expected: Array = golden["hashes"]
	var last := ""
	for index in expected.size():
		var raw := host.handle(JSON.stringify({"type": "step", "ticks": 1, "dt": 1}))
		if _frames(raw).size() != 2:
			_fail("step 期望 events+delta 两帧，实际 %d 帧" % _frames(raw).size())
			return
		last = _hash_of(raw)
		if last != str(expected[index]):
			_fail("tick %d 期望 %s 实际 %s" % [index + 1, expected[index], last])
			return

	var snapshot := host.snapshot()
	if snapshot.is_empty():
		_fail("快照为空：" + host.last_error())
		return
	print("ok=1 ticks=%d first=%s last=%s snapshot_bytes=%d" % [expected.size(), expected[0], last, snapshot.size()])
	get_tree().quit(0)


func _run_scripted(script_path: String, image: Dictionary) -> void:
	var seed := DEFAULT_SEED
	if _arg("--seed=") != "":
		seed = int(_arg("--seed="))
	var ready := _handshake(seed)
	if ready.is_empty():
		return

	var layout := _board_of(image)
	if layout.is_empty():
		_fail("镜像里没有 data/board.json")
		return
	board = load("res://board.gd").new()
	board.name = "Board"
	add_child(board)
	board.setup(int(layout["width"]), int(layout["height"]), layout["cells"], ready[0]["components"])
	board.command.connect(_on_command)

	var packed := _request_snapshot()
	if packed.is_empty():
		_fail("快照为空：" + host.last_error())
		return
	var problem: String = board.load_snapshot(packed)
	if problem != "":
		_fail(problem)
		return

	var width := int(layout["width"])
	var height := int(layout["height"])
	if board.cell_count() != width * height:
		_fail("格子节点 %d 个，不等于 %d×%d" % [board.cell_count(), width, height])
		return
	if board.unit_count() != board.entity_count():
		_fail("单位节点 %d 个，不等于实体 %d 个" % [board.unit_count(), board.entity_count()])
		return
	print("scene cells=%d units=%d entities=%d" % [board.cell_count(), board.unit_count(), board.entity_count()])

	var clicks := 0
	for line in FileAccess.get_file_as_string(script_path).split("\n"):
		var text := line.strip_edges()
		if text == "" or text.begins_with("#"):
			continue
		var parts := text.split(" ", false)
		if parts.size() < 3 or (parts[0] != "click" and parts[0] != "select"):
			_fail("看不懂这一行：" + text)
			return
		var cell := Vector2i(int(parts[1]), int(parts[2]))
		if parts[0] == "select":
			_pending = {}
			board.press(cell)
			if not _pending.is_empty():
				_fail("选中不该发命令：" + str(_pending))
				return
			var wanted: int = board.entity_at(cell)
			if wanted == 0 or board.selected() != wanted:
				_fail("选中 %s 期望 eid %d 实际 %d" % [str(cell), wanted, board.selected()])
				return
			print("select %s eid=%d" % [str(cell), wanted])
			continue
		var expected := "" if parts.size() < 4 else str(parts[3])
		if expected.begins_with("hash="):
			expected = expected.substr(5)
		_pending = {}
		board.press(cell)
		if _pending.is_empty():
			_fail("点击 %s 没有产生命令" % str(cell))
			return
		var frames := _frames(host.handle(JSON.stringify(_pending)))
		var failed := _first_error(frames)
		if expected == "refused":
			if failed == "":
				_fail("点击 %s 期望被拒，实际成功" % str(cell))
				return
			var before := _last_hash
			var packed_after_refusal := _request_snapshot()
			if packed_after_refusal.is_empty():
				_fail("被拒后取不到快照")
				return
			if _last_hash != before:
				_fail("被拒的命令改了 hash：%s → %s" % [before, _last_hash])
				return
			print("refused %s code=%s hash=%s" % [str(cell), failed, _last_hash])
		else:
			if failed != "":
				_fail("点击 %s 期望成功，实际 %s" % [str(cell), failed])
				return
			var delta := _first(frames, "delta")
			if delta.is_empty():
				_fail("点击 %s 期望 delta 帧，实际 %s" % [str(cell), str(frames)])
				return
			board.apply_delta(delta.get("changed", []))
			var packed_after_command := _request_snapshot()
			if packed_after_command.is_empty():
				_fail("命令后取不到快照")
				return
			board.load_snapshot(packed_after_command)
			if expected != "" and expected != _last_hash:
				_fail("点击 %s 期望 hash %s 实际 %s" % [str(cell), expected, _last_hash])
				return
			print("click %s hash=%s changed=%d" % [str(cell), _last_hash, delta.get("changed", []).size()])
	clicks += 1

	if board.unit_count() != board.entity_count():
		_fail("回放后单位节点 %d 个，不等于实体 %d 个" % [board.unit_count(), board.entity_count()])
		return
	var packed_after := _request_snapshot()
	if packed_after.is_empty():
		_fail("回放后快照为空")
		return
	print("ok=1 scripted ok_cmds=%d units=%d hash=%s snapshot_bytes=%d" % [clicks, board.unit_count(), _last_hash, host.snapshot().size()])
	get_tree().quit(0)


func _on_command(name: String, args: Dictionary) -> void:
	_pending = {"type": "command", "name": name, "args": args}


func _request_snapshot() -> PackedByteArray:
	var raw := host.handle(JSON.stringify({"type": "snapshot", "direction": "request"}))
	var reply := _first(_frames(raw), "snapshot")
	if reply.is_empty() or str(reply.get("direction", "")) != "reply":
		return PackedByteArray()
	_last_hash = _hash_of(raw)
	return Marshalls.base64_to_raw(str(reply["bytes"]))


## `resources` 里存 base64 的原始字节；棋盘资源是 JSON 文本。
func _board_of(image: Dictionary) -> Dictionary:
	var resources: Dictionary = image.get("resources", {})
	if not resources.has("data/board.json"):
		return {}
	var text := Marshalls.base64_to_raw(str(resources["data/board.json"])).get_string_from_utf8()
	var parsed = JSON.parse_string(text)
	return parsed if parsed is Dictionary else {}


func _hello(pack_hash: String, seed: int) -> Dictionary:
	return {
		"type": "hello",
		"protocol": "ygg/2",
		"codec": "json",
		"pack_id": "ygg:example",
		"pack_hash": pack_hash,
		"seed": seed,
	}


## `pack.image.js` 是浏览器用的模块（`export const IMAGE = {...};`），
## 这里剥掉包装取 JSON——同一份生成物、不为第二个宿主复制一份。
func _read_image(path: String) -> String:
	var text := FileAccess.get_file_as_string(path)
	var marker := "export const IMAGE = "
	var at := text.find(marker)
	if at < 0:
		return text
	text = text.substr(at + marker.length()).strip_edges()
	if text.ends_with(";"):
		text = text.substr(0, text.length() - 1)
	return text


func _json(text: String) -> Dictionary:
	var parsed = JSON.parse_string(text)
	return parsed if parsed is Dictionary else {}


## 哈希是 u64，`JSON.parse_string` 会先落成浮点（精度丢失），
## 所以从原始文本取十进制字面量，不与解析后的值比较。
func _hash_of(raw: String) -> String:
	var found := RegEx.create_from_string("\"hash\":\"([0-9]+)\"").search(raw)
	return found.get_string(1) if found != null else ""


func _first(frames: Array, kind: String) -> Dictionary:
	for frame in frames:
		if frame is Dictionary and frame.get("type") == kind:
			return frame
	return {}


func _first_error(frames: Array) -> String:
	var frame := _first(frames, "error")
	return "" if frame.is_empty() else str(frame.get("code", "error"))


func _frames(raw: String) -> Array:
	var parsed = JSON.parse_string(raw)
	return parsed if parsed is Array else []


func _arg(prefix: String) -> String:
	for argument in OS.get_cmdline_user_args():
		if argument.begins_with(prefix):
			return argument.substr(prefix.length())
	return ""


func _fail(reason: String) -> void:
	printerr("FAIL " + reason)
	get_tree().quit(1)
