# Settings and invitations

The dashboard exposes the settings of the streaming engine under the engine's own keys. Keys, defaults and value sets were read from [linckosz/moonlight-web](https://github.com/linckosz/moonlight-web) `main` at `03354fdd` (`frontend/js/ui/SettingsView.js`, `backend/src/server/AppSettings.cpp`, `routes/SystemRoutes.cpp`). The engine has no scopes of its own: it keeps browser preferences in `localStorage` (`mw-streaming-settings`) and seeds new browsers from `server.json`. Remote splits the same keys into three scopes.

## Contract

Each scope is one flat object of primitive values, with the defaults and types exported from `apps/dashboard/src/lib/types.ts`. The controls, labels and limits are in `src/lib/settings.ts`.

| Scope | Type and defaults | Saved by | Stored |
| --- | --- | --- | --- |
| Global | `GlobalSettings`, `defaultGlobalSettings` (aliases `ServerSettings`, `defaultServerSettings`) | `backend.saveServer(settings)`, owner only | `server.json` |
| Device | `DeviceSettings`, `defaultDeviceSettings` | `backend.saveDeviceSettings(id, settings, name)` | per device, on the server |
| Session | `SessionSettings`, `defaultSessionSettings` | `setSessionSetting` in the store | this browser, `remote.sessionSettings.v2`, per device |

- `normalizeSettings(defaults, raw)` keeps known keys of the right type and fills the rest, so a backend may send partial objects. `hydrate()` applies it to `server` and to every `device.settings`.
- `saveServer` copies every Global key that also exists in Session into `sessionDefaults`, which "Reset to defaults" restores.
- A scope with no controls shows the popup "No settings found." The Global scope has none for anyone but the owner.
- Numbers keep the engine's unit. `stream_bitrate` is in kbps and shown in Mbps.
- A control stays off, with the reason as its help text, when the browser cannot use it: `touch_*` needs touch input, `tearing_enabled` needs Chromium on a computer, `mic_*` needs `getUserMedia`. A control that depends on another key (for example `stream_height` on `stream_resolution = fixed`) is off while the other value does not match.
- Some portable session keys (resolution, frame rate, bitrate, scaling, volume, mouse sensitivity, statistics overlay and wheel inversion) can be exported and imported as `remote-viewer-v1` JSON from Settings. The backup never holds account, device or server data.
- The session toolbar's audio mute is separate from `playback_muted`: it lives in component state and is not saved. A session streams one monitor. The toolbar's Select monitor menu switches it live without reconnecting and is off when the host reports fewer than two. There is no all-monitors view.

## Global scope

Behavior is what the engine does with the key. "UI" is whether a control exists.

| Key | Default | Behavior | UI |
| --- | --- | --- | --- |
| `instance_name` | `""` | Name in every paired browser's header. Empty uses the computer's name. 32 characters at most | yes |
| `http_port`, `https_port` | `80`, `443` | Listener ports. A changed HTTPS port rebinds the listener | yes |
| `autostart_enabled` | `false` | Start at sign-in. Read from the OS login item, only where supported | yes |
| `cert_auth_enabled` | `false` | Certificate sign-in | yes |
| `pair_request_internet` | `false` | Pair by QR code from outside the LAN | yes |
| `internet_access_enabled` | `false` | Internet access. Forced off in the LAN-only edition | yes |
| `upnp_enabled` | `true` | UPnP port mapping | yes |
| `ice_udp_mux` | `true` | One shared UDP port for streams. Applied by a restart. Default is on for Windows, Linux and macOS | yes |
| `stun_server` | `""` | STUN server. Empty uses built-in public servers | yes |
| `transport_mode` | `auto` | One of `auto`, `all`, `webrtc-media-udp`, `webrtc-dc-udp`, `webrtc-media-tcp`, `webrtc-dc-tcp`, `wss`. `all` is the auto chain with `wss` offered. It is not offered as a choice | yes, without `all` |
| `packet_marking` | `true` | DSCP marking of stream packets | yes |
| `auto_ip_detection` | `true` | Detect the host address | yes |
| `lan_http_short_approval` | `true` | Let a TV on plain HTTP in for a while. Turning it off ends those sessions | yes |
| `lan_http_short_hours` | `8` | Hours of that access: 2, 4, 8 or 12. Anything else is refused | yes |
| `multi_session_enabled` | `false` | Several devices on one stream | yes |
| `multi_session_level` | `full` | `viewer`, `gamer`, `desktop` or `full`. An unknown value reads as `viewer` | yes |
| `viewer_mic_allowed` | `true` | Whether the host takes a viewer's microphone | yes |
| `virtual_display_exclusive` | `false` | Turn other screens off while streaming the virtual display. Windows, once the virtual display is installed | yes |
| `remote_desktop_return` | `true` | Lock the screen after a Remote Desktop session. Windows service only | yes |
| `keyboard_host_layout` | `false` | Use the host's layout for the touch keyboard. Linux only | yes |
| `debug_mode` | `false` (`true` in a dev build) | Shows debug-only options | yes |
| `verbose_logs` | `false` | Detailed logs. Counts only where the file holds it | yes |
| `stream_preset` | `balanced` | Preset a new browser starts from: `performance`, `balanced`, `quality`, `custom` | yes |
| `stream_resolution` | `auto-balanced` | Resolution rule. See Session scope | yes |
| `stream_fps` | `0` | 0 follows the screen's refresh rate | yes |
| `stream_bitrate_auto` | `true` | Bitrate follows the resolution and HDR | yes |
| `video_enhancement` | `on` | `on` or `off` | yes |
| `video_codec` | `auto` | `auto`, `h264`, `hevc`, `av1` | yes |
| `hdr_enabled`, `chroma_444_enabled` | `false` | HDR and 4:4:4 | yes |
| `mute_host_audio` | `false` | Mute the host while streaming. Off unless turned on | yes |
| `gaming_mode` | `false` | Pointer lock. The engine's page treats a missing key as on | yes |
| `show_performance_stats` | `false` | Statistics overlay | yes |
| `check_updates` | `true` | Remote's own key, not the engine's | yes |

The last block above is the engine's "defaults for first visit". It reaches a browser only until that browser saves its own.

### Global keys with no control

| Key | Default | Why there is no control |
| --- | --- | --- |
| `remember_me_days` | `90` | Set in `server.json` only. The engine warns above the default until `remember_me_days_acknowledged` matches |
| `audio_time_stretch` | `true` | File only |
| `keyboard_mapping` | `false` | File only, experimental. Shows the Keyboard Mapping button |
| `latency_flag_enabled` | `false` | File only. Paints a band on the host's screen at every click, so it is a measuring tool |
| `ice_tcp_passive`, `ice_tcp_443` | `true` | File only. TCP candidates for networks without UDP. 443 is asked for when a browser needs it |
| `native_video_codec`, `rtp_video`, `stream_worker_enabled` | engine default | Engine internals |
| `mic_device` | `""` | Host side microphone device |
| `multi_session_pin` | none | Six digits. Written by the engine's multi-session page |
| `booth_stream_pin`, `share_in_booth_mode`, `share_guests_admin_windows`, `shared_feed_enabled` | `false`, `false`, `false`, `true` | Booth and sharing features. Remote removes guest access, so they stay off |
| `remote_admin_enabled`, `remote_admin_internet`, `admin_password` | `true`, `false` | The engine's own admin sign-in. Remote signs in through the dashboard |
| `session_location_enabled`, `session_metrics_enabled`, `metrics_consent`, `internet_consent`, `update_relay_enabled` | `false`, `true`, none, none, `true` | Privacy and update relay choices of the engine |
| `debug_dev_standard_ports`, `debug_ice_drop_udp`, `debug_ice_mux_refuse`, `debug_tunnel_public_address`, `keyboard_debug` | `false` | Test hooks |
| `app_id`, `host_apps*`, `gamescope_apps`, `virtual_display_gpu`, `setup_completed`, `unique_id`, `rendezvous_*`, `tunnel`, `mux`, `media`, `domain`, `public_ip`, `lan_ip`, `cert_pem`, `cert_key`, `certificate_token`, `hmac_key`, `host_signing_key`, `provisioning_applied`, `host_session_repair_before` | none | State, identity and secrets. Never a setting, and Remote never shows them |

## Device scope

The engine keeps these in the browser. Remote keeps them per device because they depend on the host machine.

| Key | Default | Behavior | UI |
| --- | --- | --- | --- |
| `video_codec` | `auto` | `auto` asks H.264 first under the Performance preset where this browser decodes it in hardware. `pyrowave` exists in the engine for Ethernet hosts and is not offered | yes |
| `hdr_enabled` | `false` | Needs HEVC or AV1 and a screen in HDR mode. Off elsewhere | yes |
| `chroma_444_enabled` | `false` | Needs a 4:4:4 decoder | yes |
| `mute_host_audio` | `false` | Mutes the host. Fixed by the server while several devices share a stream | yes |
| `audio_source` | `all` | `all`, `focused` (the app in focus), or `app:<name>.exe`. Needs the Windows 11 native host. Other values read as `all`. The dashboard offers One app with an executable name | yes |
| `quit_app_on_stop` | `false` | Quit the streamed app when the stream ends | yes |
| `others_off` | engine: unset | Turn the host's other screens off. Unset follows the PC's default. Remote stores `false` | yes |

## Session scope

Stored in the browser, per device.

| Key | Default | Behavior | UI |
| --- | --- | --- | --- |
| `stream_preset` | `balanced` | A preset sets `stream_resolution`, `stream_fps`, `stream_bitrate_auto`, `video_enhancement` and `video_codec`. Changing one makes it `custom` | yes |
| `stream_resolution` | `auto-balanced` | `auto-perf`, `auto-balanced`, `auto`, `device`, `custom`, `fixed` | yes |
| `stream_height` | `1080` | Height for `fixed`: 720, 1080, 1440 or 2160 | yes |
| `stream_custom_width`, `stream_custom_height` | `1920`, `1080` | Size for `custom`, 360 to 4096 | yes |
| `stream_fps` | `0` | 0 follows the screen. Choices 30, 60, 90, 120, 144 | yes |
| `stream_bitrate` | `20000` | kbps. Used only when `stream_bitrate_auto` is false. Slider maximum 150 Mbps, lower under an administrator ceiling | yes |
| `stream_bitrate_auto` | `true` | Follow the estimate until the slider is moved | yes |
| `video_enhancement` | `on` | Upscale and sharpen. Not applied under Power saving | yes |
| `tearing_enabled` | `true` on Chromium desktop, else `false` | Present on decode. Chromium on a computer only | yes |
| `show_performance_stats` | `false` | Statistics overlay. For the owner it adds the engine's capture and encode statistics | yes |
| `stream_adaptive` | `true` | Adapt to the connection: lower or raise bitrate, resolution or frame rate when the connection or decoder falls behind. Each change reconnects briefly. The codec is never changed | yes |
| `stream_scale` | `fit` | `fit`, `fill` or `native` (actual size) | yes |
| `playback_volume`, `playback_muted` | `100`, `false` | Volume 0 to 100 and mute, in this browser. The computer's own volume is unchanged | yes |
| `shortcut_bindings` | `""` | JSON list of custom shortcuts, each a local key (F2, F4, F7, F8, F9, Scroll Lock or Pause) bound to a combination such as Alt+Tab, Win+D or Ctrl+Alt+Del. Older `shortcut_key` and `shortcut_action` become the first binding until the list is saved | yes |
| `fullscreen_on_start` | `false` | Asked on the launch click | yes |
| `hide_fs_handle` | `false` | Hide the full screen handle | yes |
| `gaming_mode` | `false` | Pointer lock. Only where the browser supports it | yes |
| `mouse_sensitivity` | `1` | 0.25 to 4 | yes |
| `invert_wheel` | `false` | Per device, where a wheel can be told from a trackpad | yes |
| `cmd_ctrl_swap` | `false` | Swap Cmd and Ctrl between a Mac and a PC | yes |
| `fullscreen_all_keys` | `false` | Send every key in full screen | yes |
| `touch_input` | `emulation` | `emulation` (mouse emulation) or `native`. Native touch sends each finger, up to 10, to the computer as its own touch screen (`touch down|move|up|cancel` lines). It applies only when the host reports support when the stream starts, and View Only never sends touch. Needs Windows 10 or later. Touch devices only | yes |
| `touch_screen` | `false` | Direct touch instead of a trackpad, in emulation mode. Touch devices only | yes |
| `touch_sensitivity` | `2.2` | 0.5 to 5. Touch devices only | yes |
| `touch_pad_mode` | `auto` | `auto`, `always`, `never` | yes |
| `touch_pad_scale`, `touch_pad_opacity` | `0.85`, `0.7` | 0.8 to 1.4 and 0.2 to 1 | yes |
| `touch_pad_vibrate` | `true` | Vibrate on press | yes |
| `touch_pad_outside` | `mouse` | `mouse` or `ignore` | yes |
| `power_save` | `false` | Lightest pipeline. Touch devices only in the engine | yes |
| `mic_enabled` | `false` | Send this device's microphone, once the host allows it | yes |
| `mic_quality` | `voice` | `voice` or `clean` | yes |

### Controls added for the native engine

The headless engine reads these keys directly, so the dashboard shows controls for them.

| Scope | Key | Default | Notes |
| --- | --- | --- | --- |
| Global | `native_host_enabled` | `true` | Off ends active streams |
| Global | `session_idle_timeout_minutes` | `30` | Ends a control session after this many minutes without input. `0` is never |
| Global | `max_allowed_frame_rate`, `max_allowed_bitrate` | `0` | Administrator ceilings. Bitrate is in Mbps. `0` is none |
| Global | `max_allowed_stream_resolution` | `0x0` | `width x height`, each 320 to 8192 or `0` for no limit. Replaces `max_allowed_stream_width` and `max_allowed_stream_height` |
| Device | `displayId` | `-1` | `-1` is the primary display. The session toolbar can switch a live session to another monitor |
| Device | `native_video_pipeline` | `auto` | `auto`, `d3d11` or `d3d12` |
| Device | `encoder_gpu` | `auto` | `auto`, or `<rank>:<name>` naming a GPU the computer's engine lists as able to encode (rank 1 to 16 among GPUs of that name, name up to 128 UTF-8 bytes). The dashboard offers only listed GPUs. The choice is sent as two extra settings-line fields only when the engine still lists that GPU; otherwise, and whenever the GPU cannot encode for the viewer, the engine uses Auto. A GPU other than the display's costs a copy of every frame between GPUs |
| Device | `native_tuning` | `""` | Comma-separated `key=value` with keys `gpu`, `preset`, `tu`, `vbv`, `dpb`, `winbrc` and `nvminqp` only. Other bench keys are rejected |
| Device | `intra_refresh` | `false` | Supported encoders only |
| Device | `governor_floor_percent` | `20` | Lowest bitrate the governor may choose, as a percentage |
| Session | `stream_aspect` | `auto` | Used with a fixed resolution |
| Session | `video_enhancement_algo` | `auto` | Used while video enhancement is on |

### Session keys with no control

`stream_aspect_forced`, `video_worker` (hidden, `auto`), `gamepad_profile` (`auto`, debug builds only), `touch_pad_layout` and `touch_pad_style` (edited on screen), `mic_chosen`, `stream_bitrate_preset`, `stream_custom`, `power_save_backup`, `seamless_switching`, `tearing_default_v2`. They are bookkeeping or debug options. Per browser features outside the saved object are also not offered: language, controller remapping, HID passthrough, key mapping and support links.

## Invitations

The owner invites people from Users. Nobody else sees the button or the dialog. Guest links and role editing no longer exist.

```ts
backend.inviteUser(req: InviteRequest): Promise<{ url?: string }>

interface InviteRequest {
  email: string;
  deviceId: string;
  access: "full" | "user" | "view"; // Full Access, User Access, View Only. No default
  hours?: number;                   // whole number, 1 to 8760
  delivery: "email" | "copy";
}
```

- The invited account is always a User. The dialog shows the role read only.
- `access` has no default. The buttons stay off until one is chosen.
- `hours` set makes the account a Temporary User that loses access after that many hours. Unset means access that does not end.
- `delivery: "email"` sends the invitation. `delivery: "copy"` must resolve with `url`, which the dialog shows and copies.
- `backend.removeUser(id)` revokes access. The Users table shows each person's access (`User.access`) and, for a Temporary User, when it ends (`User.expires`).
- Removed from `Backend`: `createGuestLink`, `revokeLink`, `changeRole`. Removed from state: `guestLinks`. The audit tag `Guest link` is now `Invite`.
