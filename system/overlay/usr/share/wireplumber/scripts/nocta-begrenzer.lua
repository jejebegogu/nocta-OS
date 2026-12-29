-- Begrenzer gegen Übersteuern (D-219) nur vor Stereo-Geräten: Er hat zwei Kanäle und würde Surround auf Stereo mischen.
-- Hat das Standardgerät mehr Kanäle, schaltet dieses Skript ihn ab, sonst wieder an.

SimpleEventHook {
  name = "nocta/limiter-only-for-stereo",
  before = "lib/filter-utils/rescan",
  interests = {
    EventInterest {
      Constraint { "event.type", "=", "rescan-for-linking" },
    },
  },
  execute = function (event)
    local source = event:get_source ()
    local nodes = source:call ("get-object-manager", "node")
    local metadata = source:call ("get-object-manager", "metadata")
    local limiter = nodes:lookup { Constraint { "node.name", "=", "nocta_limiter" } }
    local filters = metadata:lookup { Constraint { "metadata.name", "=", "filters" } }
    local defaults = metadata:lookup { Constraint { "metadata.name", "=", "default" } }
    if limiter == nil or filters == nil or defaults == nil then
      return
    end
    local value = defaults:find (0, "default.audio.sink")
    if value == nil then
      return
    end
    local sink = nodes:lookup { Constraint { "node.name", "=", Json.Raw (value):parse ().name } }
    if sink == nil then
      return
    end
    local surround = (tonumber (sink.properties ["audio.channels"]) or 2) > 2
    local id = limiter ["bound-id"]
    if (filters:find (id, "filter.smart.disabled") == "true") ~= surround then
      filters:set (id, "filter.smart.disabled", "Spa:String:JSON", surround and "true" or "false")
    end
  end
}:register ()
