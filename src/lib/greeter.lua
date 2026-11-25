-- ox.greeter — login flow for a greetd greeter (on top of ox.greetd).
--   G.state    "idle" | "prompt" | "busy" | "authenticated" | "started" | "error"
--   G.user     user being logged in
--   G.prompt   current auth prompt text, G.secret = true for passwords
--   G.messages info / error lines from PAM (list), G.error = last error text
--   G.login(user)          start authenticating `user`
--   G.answer(text)         answer the current prompt
--   G.start(cmd, env)      after "authenticated": start the session
--                          (cmd = {"niri-session"}, env = {"XDG_SESSION_TYPE=wayland", ...})
--   G.cancel()             abort (back to "idle")
-- Fires ox.emit("greeter", G) on every change. Set G.cmd / G.env before
-- G.login to start the session automatically once authenticated.
local G = { state = "idle", messages = {}, cmd = nil, env = nil }

local function changed() ox.emit("greeter", G) end
local handle

local function fail(desc)
  G.state, G.error, G.prompt = "error", desc or "error", nil
  ox.greetd({ type = "cancel_session" }, function() end)
  changed()
end

handle = function(r, err)
  if not r then return fail(err) end
  if r.type == "auth_message" then
    local t = r.auth_message_type
    if t == "secret" or t == "visible" then
      G.state, G.prompt, G.secret = "prompt", r.auth_message, t == "secret"
      changed()
    else
      -- info / error lines need an empty response to continue
      G.messages[#G.messages + 1] = { kind = t, text = r.auth_message }
      changed()
      ox.greetd({ type = "post_auth_message_response" }, handle)
    end
  elseif r.type == "success" then
    if G.state == "starting" then
      G.state = "started"
      changed()
    else
      G.state, G.prompt = "authenticated", nil
      changed()
      if G.cmd then G.start(G.cmd, G.env) end
    end
  elseif r.type == "error" then
    fail(r.description or r.error_type)
  else
    fail("unexpected reply " .. tostring(r.type))
  end
end

function G.login(user)
  G.user, G.state, G.error, G.prompt, G.messages = user, "busy", nil, nil, {}
  changed()
  ox.greetd({ type = "create_session", username = user }, handle)
end

function G.answer(text)
  if G.state ~= "prompt" then return end
  G.state, G.prompt = "busy", nil
  changed()
  ox.greetd({ type = "post_auth_message_response", response = text }, handle)
end

function G.start(cmd, env)
  G.state = "starting"
  changed()
  ox.greetd({ type = "start_session", cmd = cmd, env = env or {} }, handle)
end

function G.cancel()
  G.state, G.prompt, G.error = "idle", nil, nil
  ox.greetd({ type = "cancel_session" }, function() changed() end)
end

return G
