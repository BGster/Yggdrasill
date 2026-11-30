-- 地图面：坐标编解码、通行判定、空格枚举。纯函数，不碰 world / ygg。
--
-- 地形不用列存：一层楼是静态数据（`ygg.data` 只读），每 tick 拿它做纯函数判断
-- 比把 24 个格子铺成实体便宜得多，也少一类「墙会不会动」的问题。

local M = {}

M.CELL = 1000

--- 四邻（确定序：东、南、西、北）。规则里凡「并列」一律按这个顺序兜底。
M.DIRS = {
  { dx = 1, dy = 0 },
  { dx = 0, dy = 1 },
  { dx = -1, dy = 0 },
  { dx = 0, dy = -1 },
}

function M.encode(x, y)
  return x * M.CELL + y
end

function M.decode(pos)
  local y = pos % M.CELL
  return (pos - y) // M.CELL, y
end

function M.in_bounds(floor, x, y)
  return x >= 0 and y >= 0 and x < floor.width and y < floor.height
end

--- 可通行 = 落在任一房间（含走廊，走廊就是宽 1 的房间）内。
function M.open(floor, x, y)
  if not M.in_bounds(floor, x, y) then
    return false
  end
  for i = 1, #floor.rooms do
    local r = floor.rooms[i]
    if x >= r.x and x < r.x + r.w and y >= r.y and y < r.y + r.h then
      return true
    end
  end
  return false
end

--- 全部可通行格（行优先，规范序）：随机落点的取样面。
function M.cells(floor)
  local out = {}
  for y = 0, floor.height - 1 do
    for x = 0, floor.width - 1 do
      if M.open(floor, x, y) then
        out[#out + 1] = M.encode(x, y)
      end
    end
  end
  return out
end

function M.manhattan(a, b)
  local ax, ay = M.decode(a)
  local bx, by = M.decode(b)
  return math.abs(ax - bx) + math.abs(ay - by)
end

function M.dxdy(a, b)
  local ax, ay = M.decode(a)
  local bx, by = M.decode(b)
  return bx - ax, by - ay
end

--- 从空格表里按「已占位表 + 随机值」挑一格；挑不到返回 nil（楼层满了）。
function M.pick_free(floor, taken, roll)
  local cells = M.cells(floor)
  local free = {}
  for i = 1, #cells do
    if taken[cells[i]] == nil then
      free[#free + 1] = cells[i]
    end
  end
  if #free == 0 then
    return nil
  end
  return free[roll % #free + 1]
end

return M
