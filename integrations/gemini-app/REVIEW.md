# Synaptix Gemini App import

Standalone third-party integration; not bundled into the OpenClaw workspace.

Upstream: ShawTim/gemini-app2api, npm openclaw-gemini-app 0.1.13, MIT.
Source tarball SHA-256: fd72b35fdc911e8ac6e029f91cf036cef6c040bb135f7e816162b30258d231a0.
Upstream license and disclaimer are retained.

Local changes:
- Embedded OAuth client ID/secret removed. Supply GEMINI_OAUTH_CLIENT_ID and
  GEMINI_OAUTH_CLIENT_SECRET in local .openclaw/.env; never commit those values.
- Refresh scopes are limited to account identity, Assistant, and Gemini. Drive,
  Calendar, Photos, Cloud Platform, and other unrelated scopes are removed.
- Both login entry points leave terms acceptance to the user at gemini.google.com.
- HTTPS proxy requests use their CONNECT tunnel and handle tunnel socket errors.
  HTTPS and HTTP/2 verify certificates against the requested host, including IPs.
- Credential HTTP transport rejects redirects, handles empty HTTP 205 responses,
  and keeps cancellation active until the response body completes.
- Private package identity prevents accidental npm publication. Install this
  reviewed directory/archive rather than the upstream package.

Static review is not a guarantee of safety or Google support. This plugin uses
Google's private consumer Gemini protocol and a bundled desktop OAuth client.
Reduced-scope compatibility still requires a live account test. Do not broaden
scopes silently if Google rejects the narrowed exchange.

Install with OpenClaw >=2026.11.6, after reviewing the pinned commit:

    openclaw plugins install ./integrations/gemini-app

Keep Codex Commander as default. Sign in specifically for QA without selecting
the set-default option. OAuth login and inference remain separate checks.

The manifest declares the existing OAuth handler as a personal-account,
credential-only sign-in so current OpenClaw CLI and app sign-in menus can
discover it without stopping the Gateway. The handler's credential-only path
is covered by the login test and does not select a default model.

Validation: syntax checks for all 43 runtime modules; two login/refresh tests;
one rejected-proxy regression and one successful HTTPS/HTTP2 IP-certificate test.
All four pass locally. The initial three regressions also fail against the
unmodified upstream package. Tests use synthetic tokens and a public localhost
certificate/key fixture excluded from the installed package.
An independent GPT-6.1 Sol medium static review of the complete import found the
proxy defect above and no concrete credential exfiltration path. A focused
review of the proxy repair checked successive repairs. Its final remaining
finding (implicit URLSearchParams Content-Type) is not actionable for this
plugin: the only token caller, native-wire/oauth-loopback.mjs:25, always supplies
Content-Type: application/x-www-form-urlencoded. The other caller is a bodyless
userinfo GET. No supported caller depends on native fetch's implicit form header.
