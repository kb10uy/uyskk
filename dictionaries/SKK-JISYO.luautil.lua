local WEEKDAYS = { "日", "月", "火", "水", "木", "金", "土" }
local STEMS = { "甲", "乙", "丙", "丁", "戊", "己", "庚", "辛", "壬", "癸" }
local BRANCHES = { "子", "丑", "寅", "卯", "辰", "巳", "午", "未", "申", "酉", "戌", "亥" }
local ERAS = {
    { name = "令和", year = 2019, month = 5, day = 1 },
    { name = "平成", year = 1989, month = 1, day = 8 },
    { name = "昭和", year = 1926, month = 12, day = 25 },
}
-- The end of the year 3000 in UTC, after which Windows cannot convert a time.
local LAST_SECOND = 32535215999

local function era(year, month, day)
    for _, e in ipairs(ERAS) do
        if year * 10000 + month * 100 + day >= e.year * 10000 + e.month * 100 + e.day then
            local count = year - e.year + 1
            return e.name .. (count == 1 and "元" or count) .. "年"
        end
    end
end

local function normalized(year, month, day)
    return os.date("*t", os.time({ year = year, month = month, day = day, hour = 12 }))
end

local function zone(seconds, t)
    local utc = os.date("!*t", seconds)
    local days = t.year == utc.year and t.yday - utc.yday or (t.year > utc.year and 1 or -1)
    local minutes = (days * 24 + t.hour - utc.hour) * 60 + t.min - utc.min
    return ("%s%02d:%02d"):format(minutes < 0 and "-" or "+", math.abs(minutes) // 60, math.abs(minutes) % 60)
end

local function rfc3339(seconds, utc)
    local t = os.date(utc and "!*t" or "*t", seconds)
    local offset = utc and "Z" or zone(seconds, t)
    return ("%04d-%02d-%02dT%02d:%02d:%02d%s"):format(t.year, t.month, t.day, t.hour, t.min, t.sec, offset)
end

return {
    date = function(_, offset)
        local now = os.date("*t")
        local t = normalized(now.year, now.month, now.day + (tonumber(offset) or 0))
        local weekday = "(" .. WEEKDAYS[t.wday] .. ")"
        local short = ("%d月%d日"):format(t.month, t.day)
        local long = t.year .. "年" .. short
        local japanese = era(t.year, t.month, t.day)
        return {
            ("%04d-%02d-%02d"):format(t.year, t.month, t.day),
            ("%04d/%02d/%02d"):format(t.year, t.month, t.day),
            long,
            long .. weekday,
            japanese and japanese .. short or "",
            short .. weekday,
            ("%d/%d"):format(t.month, t.day),
        }
    end,
    year = function(_, offset)
        local year = os.date("*t").year + (tonumber(offset) or 0)
        return { year .. "年", era(year, 12, 31) or "", tostring(year) }
    end,
    month = function(_, offset)
        local now = os.date("*t")
        local t = normalized(now.year, now.month + (tonumber(offset) or 0), 1)
        return {
            t.month .. "月",
            ("%d年%d月"):format(t.year, t.month),
            ("%04d-%02d"):format(t.year, t.month),
            ("%04d/%02d"):format(t.year, t.month),
        }
    end,
    weekday = function()
        local name = WEEKDAYS[os.date("*t").wday]
        return { name .. "曜日", name .. "曜", "(" .. name .. ")" }
    end,
    eto = function()
        local year = os.date("*t").year
        local branch = BRANCHES[(year - 4) % 12 + 1]
        return { branch, STEMS[(year - 4) % 10 + 1] .. branch }
    end,
    time = function()
        local t = os.date("*t")
        return {
            ("%02d:%02d"):format(t.hour, t.min),
            ("%d時%d分"):format(t.hour, t.min),
            ("%s%d時%d分"):format(t.hour < 12 and "午前" or "午後", t.hour % 12, t.min),
            ("%02d:%02d:%02d"):format(t.hour, t.min, t.sec),
        }
    end,
    datetime = function()
        local now = os.time()
        local t = os.date("*t", now)
        local date = ("%04d-%02d-%02d"):format(t.year, t.month, t.day)
        return {
            ("%s %02d:%02d"):format(date, t.hour, t.min),
            ("%04d/%02d/%02d %02d:%02d"):format(t.year, t.month, t.day, t.hour, t.min),
            rfc3339(now),
        }
    end,
    unixtime = function()
        return tostring(os.time())
    end,
    ununix = function(context)
        local seconds = math.tointeger(tonumber(context.numbers[1]))
        if seconds and seconds <= LAST_SECOND then
            return { rfc3339(seconds), rfc3339(seconds, true) }
        end
    end,
    coin = function()
        return math.random(2) == 1 and "表" or "裏"
    end,
    uuid = function()
        return ("%08x-%04x-%04x-%04x-%012x"):format(
            math.random(0, 0xffffffff),
            math.random(0, 0xffff),
            0x4000 | math.random(0, 0xfff),
            0x8000 | math.random(0, 0x3fff),
            math.random(0, 0xffffffffffff)
        )
    end,
}
