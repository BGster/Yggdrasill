extends Control
## 棋盘呈现：格子与单位都是**真节点**（headless 下也能数），点击只翻译成 `command`，
## 一格规则逻辑都没有。快照解码的偏移全部取自生成物 `snapshot_fields.gd`。
##
## 与 `hosts/h5` 的分工一致：本文件只做三件事——建格子、按值画单位、把点击变成命令。

signal command(name: String, args: Dictionary)

const SNAPSHOT := preload("res://snapshot_fields.gd")
const CELL := 56.0
const PAD := 12.0

var _width := 0
var _height := 0
var _components: Array = []          ## ready.components（[{id,name,kind}]）
var _cid_by_name := {}
var _entities := {}                  ## eid -> {cid: 值}
var _cells: Array[ColorRect] = []
var _units := {}                     ## eid -> ColorRect
var _selected := 0


func setup(width: int, height: int, cells: Array, components: Array) -> void:
	_width = width
	_height = height
	_components = components
	for component in components:
		_cid_by_name[str(component["name"])] = int(component["id"])
	custom_minimum_size = Vector2(_width * CELL + PAD * 2, _height * CELL + PAD * 2)
	size = custom_minimum_size
	mouse_filter = Control.MOUSE_FILTER_STOP
	_build_cells(cells)


func cell_count() -> int:
	return _cells.size()


func unit_count() -> int:
	return _units.size()


func entity_count() -> int:
	return _entities.size()


## 格子上站着的实体（0 = 空）。
func entity_at(cell: Vector2i) -> int:
	return _unit_at(cell)


func selected() -> int:
	return _selected


func snapshot_tick_of(bytes: PackedByteArray) -> int:
	return bytes.decode_u32(SNAPSHOT.MAGIC.size() + 2 + 2) if bytes.size() > 16 else -1


## 快照 → 实体表（布局见生成物；魔数与格式版本不符即报错，不猜）。
func load_snapshot(bytes: PackedByteArray) -> String:
	if bytes.size() < SNAPSHOT.MAGIC.size() + 4:
		return "快照太短"
	for index in SNAPSHOT.MAGIC.size():
		if bytes[index] != SNAPSHOT.MAGIC[index]:
			return "快照魔数不符"
	if bytes.decode_u16(SNAPSHOT.MAGIC.size()) != SNAPSHOT.FMT_VERSION:
		return "快照格式版本不符"

	var fixed: Dictionary = SNAPSHOT.FIXED
	var off: int = SNAPSHOT.MAGIC.size() + 2 + 2
	off += int(fixed["tick"]) + int(fixed["nextEntity"])

	var comp_n := bytes.decode_u32(off)
	off += int(fixed["count"])
	var snap_comps: Array = []
	for _i in comp_n:
		var name_len := bytes.decode_u16(off)
		off += int(fixed["compNameLen"])
		var name := bytes.slice(off, off + name_len).get_string_from_utf8()
		off += name_len
		var ty := bytes.decode_u8(off)
		off += int(fixed["compType"]) + int(fixed["compFracBits"])
		snap_comps.append({"name": name, "ty": ty})

	var res_n := bytes.decode_u32(off)
	off += int(fixed["count"]) + res_n * int(fixed["resPair"])
	off += int(fixed["rngSeed"])
	var rng_n := bytes.decode_u32(off)
	off += int(fixed["count"])
	for _i in rng_n:
		var name_len := bytes.decode_u16(off)
		off += int(fixed["compNameLen"]) + name_len + int(fixed["rngWords"])

	var arch_n := bytes.decode_u32(off)
	off += int(fixed["count"])

	var decoded := {}
	for _a in arch_n:
		var comp_cnt := bytes.decode_u16(off)
		off += int(fixed["archCompCount"])
		var idxs: Array = []
		for _k in comp_cnt:
			idxs.append(bytes.decode_u16(off))
			off += int(fixed["archCompIdx"])
		var row_n := bytes.decode_u32(off)
		off += int(fixed["archRows"])
		var ids: Array = []
		for _r in row_n:
			var eid := bytes.decode_u64(off)
			ids.append(eid)
			if not decoded.has(eid):
				decoded[eid] = {}
			off += int(fixed["entityId"])
		for idx in idxs:
			var column: Dictionary = snap_comps[int(idx)]
			var ty := int(column["ty"])
			var cid: int = int(_cid_by_name.get(str(column["name"]), -1))
			var layout: Dictionary = SNAPSHOT.COLUMN.get(ty, {})
			if ty == int(SNAPSHOT.TYPE_TAG["tag"]):
				continue
			for row in row_n:
				var value: Variant
				if ty == int(SNAPSHOT.TYPE_TAG["number"]):
					value = bytes.decode_s64(off)
					off += int(layout["fixed"])
				elif ty == int(SNAPSHOT.TYPE_TAG["boolean"]):
					value = bytes.decode_u8(off) != 0
					off += int(layout["fixed"])
				elif ty == int(SNAPSHOT.TYPE_TAG["string"]):
					var str_len := bytes.decode_u32(off)
					off += int(layout["lenPrefix"])
					value = bytes.slice(off, off + str_len).get_string_from_utf8()
					off += str_len
				else:
					value = bytes.decode_u64(off)
					off += int(layout["fixed"])
				if cid >= 0:
					decoded[ids[row]][cid] = value

	_entities = decoded
	_prune_units()
	_refresh_units()
	if not _entities.is_empty() and not _entities.has(_selected):
		_selected = _entities.keys()[0]
	return ""


## `delta.changed` 自带被写单元格的值（内核只报值写入，不报结构变更）。
func apply_delta(rows: Array) -> void:
	for row in rows:
		var eid := int(row["eid"])
		if not _entities.has(eid):
			_entities[eid] = {}
		for cell in row["comps"]:
			var cid := int(cell["cid"])
			var values: Array = cell.get("values", [])
			if not values.is_empty():
				_entities[eid][cid] = _scalar(values[0])
	_prune_units()
	_refresh_units()


## 点击 → 命令：点已选单位=选中；点别的单位=attack；点空格=move（越界/斜走交给内核拒）。
func press(cell: Vector2i) -> void:
	if not _in_bounds(cell):
		return
	var target := _unit_at(cell)
	if target != 0:
		if target == _selected:
			return
		if _selected == 0:
			_selected = target
			return
		command.emit("attack", {"id": _selected, "target": target})
		return
	if _selected == 0:
		return
	var here := _cell_of(_pos_of(_selected))
	command.emit("move", {"id": _selected, "dx": cell.x - here.x, "dy": cell.y - here.y})


## 线上值带类型包装（`{"int":1}`/`{"uint":1000}`/`{"str":"x"}`/`{"bool":true}`）。
func _scalar(value: Variant) -> Variant:
	if value is Dictionary:
		for key in ["int", "uint", "str", "bool"]:
			if value.has(key):
				return value[key]
	return value


func _gui_input(event: InputEvent) -> void:
	if event is InputEventMouseButton and event.pressed and event.button_index == MOUSE_BUTTON_LEFT:
		press(_cell_from_position(event.position))


func _build_cells(cells: Array) -> void:
	for child in _cells:
		child.queue_free()
	_cells.clear()
	for y in _height:
		for x in _width:
			var rect := ColorRect.new()
			rect.name = "cell_%d_%d" % [x, y]
			rect.position = Vector2(PAD + x * CELL, PAD + y * CELL)
			rect.size = Vector2(CELL - 2, CELL - 2)
			var wall := int(cells[y * _width + x]) if y * _width + x < cells.size() else 0
			rect.color = Color(0.18, 0.19, 0.22) if wall == 1 else Color(0.10, 0.12, 0.15)
			add_child(rect)
			_cells.append(rect)


func _prune_units() -> void:
	for eid in _units.keys():
		if not _entities.has(eid):
			_units[eid].queue_free()
			_units.erase(eid)


func _refresh_units() -> void:
	for eid in _entities:
		var pos := _pos_of(int(eid))
		if pos < 0:
			continue
		var cell := _cell_of(pos)
		var node: ColorRect = _units.get(eid)
		if node == null:
			node = ColorRect.new()
			node.name = "unit_%d" % int(eid)
			node.size = Vector2(CELL - 14, CELL - 14)
			add_child(node)
			_units[eid] = node
		node.position = Vector2(PAD + cell.x * CELL + 6, PAD + cell.y * CELL + 6)
		node.color = Color(0.35, 0.55, 0.95) if _team_of(int(eid)) == 0 else Color(0.85, 0.35, 0.35)
		node.modulate = Color(1, 1, 1) if int(eid) != _selected else Color(1.4, 1.4, 1.2)


func _unit_at(cell: Vector2i) -> int:
	for eid in _entities:
		if _cell_of(_pos_of(int(eid))) == cell:
			return int(eid)
	return 0


func _pos_of(eid: int) -> int:
	var columns: Dictionary = _entities.get(eid, {})
	var cid: int = int(_cid_by_name.get("pos", -1))
	var raw: Variant = columns.get(cid, -1)
	return raw if raw is int else -1


func _team_of(eid: int) -> int:
	var columns: Dictionary = _entities.get(eid, {})
	var cid: int = int(_cid_by_name.get("team", -1))
	var raw: Variant = columns.get(cid, 0)
	return raw if raw is int else 0


## `pos` 的编码：`x * 1000 + y`（与 `packs/example/src/board.lua` 的 `encode` 同口径）。
func _cell_of(pos: int) -> Vector2i:
	return Vector2i(int(pos / 1000), pos % 1000)


func _in_bounds(cell: Vector2i) -> bool:
	return cell.x >= 0 and cell.y >= 0 and cell.x < _width and cell.y < _height


func _cell_from_position(point: Vector2) -> Vector2i:
	return Vector2i(int((point.x - PAD) / CELL), int((point.y - PAD) / CELL))
