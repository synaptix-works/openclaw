// Default public OAuth desktop client configuration and lightweight error helper.
export function fault(code, status = 400) {
  return Object.assign(new Error(code), { code, status });
}

export const DEFAULT_OAUTH_PROFILE = Object.freeze({
  context: 2,
  enableFst: true,
  clientId: "",
  clientSecret: "",
  scopes: Object.freeze([
    "openid",
    "https://www.googleapis.com/auth/userinfo.email",
    "https://www.googleapis.com/auth/userinfo.profile",
    "https://www.googleapis.com/auth/assistant",
    "https://www.googleapis.com/auth/gemini",
  ]),
});
