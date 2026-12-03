import assert from 'node:assert/strict';
import test from 'node:test';
import { createOpenClawAuthHandlers } from './extensions/openclaw/auth.js';
import { createGeminiOAuthAuth } from './extensions/pi/auth.js';

// No network or real credentials: exercise the login and refresh owners.
function setup() {
  let termsCalls = 0;
  const configs = [];
  const deps = {
    env: { GEMINI_OAUTH_CLIENT_ID: '123456789-synthetic.apps.googleusercontent.com', GEMINI_OAUTH_CLIENT_SECRET: 'synthetic-client' },
    startLoopbackLogin: async config => {
      configs.push(config);
      return { authorizationUrl: 'https://accounts.google.com/example',
        done: Promise.resolve({ refreshToken: 'synthetic-refresh' }), close() {} };
    },
    refreshNativeCredential: async config => {
      configs.push(config);
      return { accessToken: 'synthetic-access', refreshToken: 'synthetic-refresh', expiresInSeconds: 3600 };
    },
    acceptGoogleMainTerms: async () => { termsCalls++; },
    fetchGoogleSubscription: async () => ({ payload: Buffer.alloc(0) }),
    decodeSubscription: () => ({ tier: 'pro' }),
    identifyGoogleAccount: async () => ({ email: 'qa@example.test' }),
  };
  return { deps, check() {
    assert.equal(termsCalls, 0, 'login must not accept legal terms');
    assert.ok(configs.length >= 3, 'both login and refresh must use reviewed config');
    for (const config of configs) {
      assert.ok(config.refreshScopes.includes('https://www.googleapis.com/auth/gemini'));
      for (const scope of config.refreshScopes) {
        assert.ok(new Set(['openid', 'https://www.googleapis.com/auth/userinfo.email',
          'https://www.googleapis.com/auth/userinfo.profile',
          'https://www.googleapis.com/auth/assistant',
          'https://www.googleapis.com/auth/gemini']).has(scope), `Unrelated scope: ${scope}`);
      }
    }
  } };
}

test('OpenClaw QA login and refresh keep permissions narrow and terms manual', async () => {
  const fixture = setup();
  const auth = createOpenClawAuthHandlers(fixture.deps);
  const result = await auth.runOpenClawOAuthLogin({ credentialOnly: true,
    prompter: { note: async () => {}, progress: () => ({ update() {}, stop() {} }) },
    openUrl: async () => {} });
  assert.equal(result.defaultModel, undefined, 'credential-only login preserves Commander');
  assert.equal(result.profiles[0].profileId, 'gemini-app:qa@example.test');
  const refreshed = await auth.refreshOpenClawOAuth(result.profiles[0].credential);
  assert.equal(refreshed.subscriptionTier, 'pro');
  fixture.check();
});

test('callback login and refresh also leave terms manual and permissions narrow', async () => {
  const fixture = setup();
  const auth = createGeminiOAuthAuth(fixture.deps);
  const credential = await auth.login({ notify() {} });
  await auth.refresh(credential);
  fixture.check();
});
