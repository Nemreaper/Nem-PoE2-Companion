-- MIT License
--
-- Copyright (c) 2027 Nemreaper (Nem-PoE2-Companion)
--
-- Permission is hereby granted, free of charge, to any person obtaining a copy
-- of this software and associated documentation files (the "Software"), to deal
-- in the Software without restriction, including without limitation the rights
-- to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
-- copies of the Software, and to permit persons to whom the Software is
-- furnished to do so, subject to the following conditions:
--
-- The above copyright notice and this permission notice shall be included in all
-- copies or substantial portions of the Software.
--
-- THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
-- IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
-- FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
-- AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
-- LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
-- OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
-- SOFTWARE.

-- Headless PoB2 calculation engine bootstrap shim for Nem-PoE2-Companion.
-- Strictly offline, path-pinned, stdout-silent (NDJSON protocol owns stdout),
-- and isolated from any standalone Path of Building 2 user installation.

-- Standalone lua CLI defines global `arg`; embedded luaL_newstate does not.
arg = arg or {}

local function normalize_dir(p)
	if type(p) ~= "string" or p == "" then
		return "."
	end
	p = p:gsub("\\", "/")
	p = p:gsub("/+$", "")
	if p == "" then
		return "/"
	end
	return p
end

local runtime_dir = normalize_dir(__NEM_POB2_RUNTIME_DIR__ or "..")
local script_dir = runtime_dir .. "/src"
local user_dir = normalize_dir(__NEM_POB2_USER_DIR__ or (runtime_dir .. "/isolated-user"))

-- Strictly pin Lua module search paths to the staged runtime directory.
package.path = table.concat({
	runtime_dir .. "/lua/?.lua",
	runtime_dir .. "/lua/?/init.lua",
	script_dir .. "/?.lua",
}, ";")
package.cpath = runtime_dir .. "/?.dll"

-- Hard offline enforcement: block lcurl / socket network modules.
package.preload["lcurl.safe"] = function()
	return {}
end
package.preload["lcurl"] = function()
	return {}
end

-- Self-contained MIT base64 implementation replacing LGPL runtime/lua/base64.lua.
package.preload["base64"] = function()
	local b64_chars = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"
	local enc_map = {}
	local dec_map = {}
	for i = 1, #b64_chars do
		local c = b64_chars:sub(i, i)
		enc_map[i - 1] = c
		dec_map[c:byte()] = i - 1
	end

	local function encode(data)
		if type(data) ~= "string" then
			return ""
		end
		local out = {}
		local n = #data
		local i = 1
		local k = 1
		while i <= n do
			local a = data:byte(i) or 0
			local b = data:byte(i + 1)
			local c = data:byte(i + 2)
			local b_val = b or 0
			local c_val = c or 0
			local triple = a * 65536 + b_val * 256 + c_val
			out[k] = enc_map[math.floor(triple / 262144) % 64]
			out[k + 1] = enc_map[math.floor(triple / 4096) % 64]
			out[k + 2] = b and enc_map[math.floor(triple / 64) % 64] or "="
			out[k + 3] = c and enc_map[triple % 64] or "="
			k = k + 4
			i = i + 3
		end
		return table.concat(out)
	end

	local function decode(data)
		if type(data) ~= "string" then
			return ""
		end
		local out = {}
		local k = 1
		local acc = 0
		local bits = 0
		for i = 1, #data do
			local byte = data:byte(i)
			if byte == 61 then -- '='
				break
			end
			local val = dec_map[byte]
			if val ~= nil then
				acc = acc * 64 + val
				bits = bits + 6
				if bits >= 8 then
					bits = bits - 8
					local div = 2 ^ bits
					local out_byte = math.floor(acc / div) % 256
					acc = acc % div
					out[k] = string.char(out_byte)
					k = k + 1
				end
			end
		end
		return table.concat(out)
	end

	return {
		encode = encode,
		decode = decode,
	}
end

-- Capture Rust-registered host functions before loading _SimpleGraphic.def.lua,
-- which defines dummy stub bodies for Deflate/Inflate/GetTime/ConPrintf.
local host_inflate = __nem_inflate or Inflate
local host_deflate = __nem_deflate or Deflate
local host_get_time = __nem_get_time or GetTime

-- Load SimpleGraphic headless definitions from runtime root.
dofile(runtime_dir .. "/_SimpleGraphic.def.lua")

-- Keep stdout exclusively for the worker NDJSON protocol.
local function write_stderr(msg)
	if io and io.stderr then
		io.stderr:write("[pob2-lua] ", tostring(msg), "\n")
	end
end

print = function(...)
	local parts = {}
	local n = select("#", ...)
	for i = 1, n do
		parts[i] = tostring(select(i, ...))
	end
	write_stderr(table.concat(parts, "\t"))
end

function ConPrintf(fmt, ...)
	if type(fmt) == "string" then
		local ok, formatted = pcall(string.format, fmt, ...)
		if ok then
			if formatted:match("^Image '.*' not found") or formatted:match("^missing node ") then
				return
			end
			write_stderr(formatted)
			return
		end
	end
	write_stderr(tostring(fmt))
end

-- Override ImageHandle so :ImageSize() always returns 1, 1 (prevents 0/0 NaN).
local nemImageHandleClass = {}
nemImageHandleClass.__index = nemImageHandleClass

function NewImageHandle()
	return setmetatable({ valid = false }, nemImageHandleClass)
end

function nemImageHandleClass:Load(_fileName, ...)
	self.valid = true
end

function nemImageHandleClass:LoadArtRectangle(...) end
function nemImageHandleClass:LoadArtArcBand(...) end
function nemImageHandleClass:Unload()
	self.valid = false
end
function nemImageHandleClass:IsValid()
	return self.valid
end
function nemImageHandleClass:IsLoading()
	return false
end
function nemImageHandleClass:SetLoadingPriority(_priority) end
function nemImageHandleClass:ImageSize()
	return 1, 1
end

function GetVirtualScreenSize()
	return 1920, 1080
end

function GetScreenSize()
	return 1920, 1080
end

-- Isolate all paths strictly inside the runtime and ephemeral worker directory.
function GetScriptPath()
	return script_dir
end

function GetRuntimePath()
	return runtime_dir
end

function GetUserPath()
	return user_dir
end

function GetWorkDir()
	return script_dir
end

function SetWorkDir(_path) end
function MakeDir(_path)
	return true
end
function RemoveDir(_path, _recurse) end
function NewFileSearch(_pattern, _dirsOnly)
	return nil
end
function LaunchSubScript(...)
	return nil
end
function AbortSubScript(_ssID) end
function IsSubScriptRunning(_ssID)
	return false
end
function OpenURL(_url)
	return "disabled in headless worker"
end
function SpawnProcess(_cmd, _args) end

-- Restore Rust flate2 Inflate/Deflate and monotonic timer globals.
if type(host_inflate) == "function" then
	Inflate = host_inflate
end
if type(host_deflate) == "function" then
	Deflate = host_deflate
end
if type(host_get_time) == "function" then
	GetTime = host_get_time
end

-- Callback table required by Launch.lua.
__callbackTable__ = {}

function runCallback(name, ...)
	if __callbackTable__[name] then
		return __callbackTable__[name](...)
	elseif __mainObject__ and __mainObject__[name] then
		return __mainObject__[name](__mainObject__, ...)
	end
end

-- Load Launch.lua (sets __mainObject__ via SetMainObject(launch)).
dofile(script_dir .. "/Launch.lua")

-- CRITICAL (F2): Stub update hooks AFTER dofile("Launch.lua") and BEFORE OnInit()
-- because Launch:OnInit() resets devMode = false and invokes CheckForUpdate(true),
-- which would index a nil handle without unstaged UpdateCheck.lua.
__mainObject__.CheckForUpdate = function() end
__mainObject__.ApplyUpdate = function() end
__mainObject__.continuousIntegrationMode = false

runCallback("OnInit")
runCallback("OnFrame")

if __mainObject__.promptMsg then
	error("PoB2 headless startup failed: " .. tostring(__mainObject__.promptMsg))
end

if __mainObject__.main then
	-- Never persist Settings.xml to disk from the ephemeral worker process.
	__mainObject__.main.SaveSettings = function() end
	__mainObject__.main.LoadSettings = function() end
end

build = __mainObject__.main and __mainObject__.main.modes and __mainObject__.main.modes["BUILD"]

local function finite_number(v)
	if type(v) ~= "number" or v ~= v or v == math.huge or v == -math.huge then
		return 0
	end
	return v
end

local function extract_dps(out)
	if type(out) ~= "table" then
		return 0
	end
	local combined = finite_number(out.CombinedDPS)
	if combined > 0 then
		return combined
	end
	local full = finite_number(out.FullDPS)
	if full > 0 then
		return full
	end
	local total = finite_number(out.TotalDPS)
	if total > 0 then
		return total
	end
	if type(out.Minion) == "table" then
		local minion_combined = finite_number(out.Minion.CombinedDPS)
		if minion_combined > 0 then
			return minion_combined
		end
		local minion_total = finite_number(out.Minion.TotalDPS)
		if minion_total > 0 then
			return minion_total
		end
	end
	return combined
end

local function extract_main_skill_label(b)
	if not b or not b.skillsTab or not b.skillsTab.socketGroupList then
		return ""
	end
	local idx = b.mainSocketGroup or 1
	local group = b.skillsTab.socketGroupList[idx]
	if not group then
		return ""
	end
	if type(group.displayLabel) == "string" and group.displayLabel ~= "" then
		return group.displayLabel
	end
	if type(group.label) == "string" and group.label ~= "" then
		return group.label
	end
	return ""
end

local function pack_output_stats(out, main_skill)
	return {
		combined_dps = extract_dps(out),
		total_ehp = finite_number(out and out.TotalEHP),
		life = finite_number(out and out.Life),
		energy_shield = finite_number(out and out.EnergyShield),
		main_skill = main_skill or "",
	}
end

function __nem_load_build(xml_text)
	if type(xml_text) ~= "string" or xml_text == "" then
		error("build_xml must be a non-empty XML string")
	end
	__mainObject__.promptMsg = nil
	__mainObject__.main:SetMode("BUILD", false, "CompanionBuild", xml_text)
	runCallback("OnFrame")
	if __mainObject__.promptMsg then
		local msg = tostring(__mainObject__.promptMsg)
		__mainObject__.promptMsg = nil
		error("PoB2 failed to load build XML: " .. msg)
	end
	build = __mainObject__.main.modes["BUILD"]
	if not build or not build.calcsTab then
		error("PoB2 BUILD mode did not initialize calcsTab")
	end
	build.calcsTab:BuildOutput()
	return true
end

function __nem_eval_swap(slot_name, candidate_item_raw, include_ehp)
	if not build or not build.calcsTab then
		error("No PoB2 build loaded")
	end
	if type(slot_name) ~= "string" or slot_name == "" then
		error("slot_name must be non-empty")
	end
	if type(candidate_item_raw) ~= "string" or candidate_item_raw:match("^%s*$") then
		error("candidate_item_raw must be non-empty")
	end

	local item = new("Item"):Item(candidate_item_raw)
	if not item or not item.base or not item.baseName then
		error("Failed to parse candidate item text in PoB2")
	end
	item:BuildModList()

	local calcFunc, baseOut = build.calcsTab:GetMiscCalculator()
	if type(calcFunc) ~= "function" or type(baseOut) ~= "table" then
		build.calcsTab:BuildOutput()
		calcFunc, baseOut = build.calcsTab:GetMiscCalculator()
	end
	if type(calcFunc) ~= "function" or type(baseOut) ~= "table" then
		error("PoB2 GetMiscCalculator unavailable")
	end

	local want_ehp = include_ehp ~= false
	local newOut = calcFunc({ repSlotName = slot_name, repItem = item }, true, nil, not want_ehp)
	if type(newOut) ~= "table" then
		error("PoB2 swap calculator returned nil output")
	end

	local main_skill = extract_main_skill_label(build)
	return pack_output_stats(baseOut, main_skill), pack_output_stats(newOut, main_skill)
end
