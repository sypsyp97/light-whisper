# Device sign-in verification

Checked on Windows against the Light Whisper 1.8.3 source at `f91be686` plus the working-tree changes. Pi's xAI device flow and Codex pending responses were compared at revision `b9aae359`. The managed ChatGPT browser registration and the Codex device flow use different clients. [Pi xAI implementation](https://github.com/earendil-works/pi/blob/b9aae35961ad04dac4eba04fd64e66678efe9d12/packages/ai/src/auth/oauth/xai.ts) · [Pi Codex implementation](https://github.com/earendil-works/pi/blob/b9aae35961ad04dac4eba04fd64e66678efe9d12/packages/ai/src/auth/oauth/openai-codex.ts)

## Observed failures and regression surfaces

| Action | Original failure | Verification |
| --- | --- | --- |
| Start Grok device login | The settings page required another click to start polling. The backend selected the plain URL when xAI also provided a prefilled URL, polled immediately and ignored the challenge expiry. | React settings tests and a Chromium run of the frontend bundle drove start, code display, polling and cancellation through a synthetic Tauri boundary. Native tests exercised the HTTP requests and response-body deadlines against loopback fixtures. |
| Leave device authorization unfinished | An automatic poll could keep retry and browser sign-in disabled until expiry. | Cancelling the displayed challenge wakes the native operation, preserves the previous session and lets the user retry. Tests cover cancellation before and during polling, replacement, logout and late completion. |
| Refresh an existing Grok session | Nine of twelve HTTP fixture cases classified transient or unrelated errors as grounds for deleting the session. | The native refresh adapter retains the session unless a 400 or 401 carries a structured terminal grant error. |
| Poll a Codex device code | Pending responses in the provider's JSON shape ended polling early. A retry could also start after its deadline. | Loopback tests cover string and nested error codes, legacy pending statuses, denial, expiry, backoff, and elapsed deadlines. |
| Switch model provider during an unfinished sign-in | A late successful Grok or ChatGPT login populated the selected provider's picker with the previous provider's models. | Rendered settings tests cover both provider switches and renewed access to the same account. Model discovery follows the currently selected provider and its successful-login revision. |

A live unauthenticated request to xAI's advertised device endpoint returned HTTP 200, a 5-second poll interval and a 1,800-second lifetime. The plain and prefilled URLs both used `accounts.x.ai`. No verification code or token was retained. Completing provider consent and checking the entitlements on a real subscription require an interactive account. [xAI discovery](https://auth.x.ai/.well-known/openid-configuration)

## Bounded checks

| Model | Production behavior covered | Distinct states | Negative controls |
| --- | --- | ---: | ---: |
| `oauth-refresh/GrokRefresh` | Refresh response classification and session invalidation | 71 | 3 |
| `oauth-device-protocol/DeviceProtocol` | Challenge binding, first poll, deadline, denial and backoff | 450 | 6 |
| `oauth-device-protocol/DeviceCancel` | Cancelling an issued or claimed challenge, preserving the account, waking work and retiring a previous operation | 25 | 5 |
| `oauth-device-ui/DeviceAuthorization` | One poll per attempt, visible code, cancellation and cleanup | 13 | 4 |
| `oauth-device-ui/CatalogAfterLogin` | Provider selection and catalog refresh after a completed login | 11 | 2 |

TLC 1.7.4 exhausted each positive configuration. All 20 negative configurations violated their intended properties. The pre-existing lifecycle and storage models also passed, with 25,630 and 56 distinct states respectively. The models abstract HTTP and persistent writes. Native HTTP fixtures, state-owner tests and rendered UI checks exercise those boundaries separately.

## Measurements on the final code

- The frontend suite passed 1,008 tests plus its separate fluidity test. Both affected settings test files passed 100 tests. The native library passed 978 tests with 16 explicitly ignored. TypeScript, the production build, bundle budget, ESLint, Rust formatting and Clippy with warnings denied passed.
- V8 measured 28 of 28 statements and 12 of 12 branches in the selected login handlers and catalog revision updates. Stryker caught all 40 device and cancellation mutants and six of eight catalog mutants. The two surviving changes decrement the revision. Each still changes the provider's catalog identity on every login.
- The isolated native protocol measurement used the production function bodies and native HTTP fixtures. It covered 200 of 205 executable lines in ten routines and all 28 branch outcomes emitted by LLVM. The remaining five lines forward a request to the fixed xAI endpoint. Of 48 source mutants, 39 were caught in the full run, eight failed to compile and one encountered a Windows linker error. An isolated replay caught that ninth case at the intended assertion. Separate negative runs confirmed that either provider's body timeout could be detected.
- Six changed session-owner methods covered 93 of 93 executable lines and 19 of 22 emitted branch outcomes. The three remaining outcomes conflict with the owner's generation and token invariants. The full state module generated 60 mutants. The initial run caught 36, rejected 21 at compile time, timed out on one and left two equivalent ownership checks. Replaying the timed-out mutation against the stale-login assertion caught it.

## Reproduction

Run the frontend and Rust tests from the repository root. The Rust protocol tests use a local HTTP fixture and the lifecycle tests use synthetic sessions.

```sh
pnpm exec vitest run src/pages/__tests__/SettingsPageProviderDiscovery.test.tsx src/pages/__tests__/SettingsPageGrokBuildAuth.test.ts
cargo test --manifest-path src-tauri/Cargo.toml --lib device_protocol
cargo test --manifest-path src-tauri/Cargo.toml --lib device_cancel
cargo test --manifest-path src-tauri/Cargo.toml --lib grok_refresh_response
```

With a local TLA+ tools jar, run each model from its directory, for example `java -cp <jar> tlc2.TLC -workers 1 -config none.cfg DeviceProtocol.tla`. Use `Cancel-none.cfg` with `DeviceCancel.tla`, `structured.cfg` with `GrokRefresh.tla`, and the matching model name for each positive UI configuration.
