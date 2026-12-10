# Provider catalog

The catalog is the trusted source of provider identity, free-tier
classification, rate limits, and model availability. It ships as an embedded
snapshot (`crates/catalog/data/providers.json`, currently **88 providers /
471 models**) and can optionally refresh from live endpoints behind the
`live` cargo feature.

The catalog is treated as **untrusted input**: parsed leniently (unknown
fields tolerated, missing fields defaulted), validated conservatively, and
never executed. No provider scripts are ever downloaded or run.

## Free-tier honesty rules

Every provider carries a `free_tier` classification:

| Value | Meaning |
| --- | --- |
| `truly_free` | Genuinely free, no expiry, no payment requirement |
| `trial_credits` | Limited-time promotional credits; not permanent free access |
| `expired` | Free access has ended or is unclear; never presented as free |
| `unknown` | Unverified; treated with suspicion |

Enforcement in code, not just documentation:

- The **truly-free search filter** (`SearchFilter::TrulyFreeOnly`) excludes
  any provider whose signup requirement is `credit_card`, even when the
  catalog lists a free tier — a card gate is a payment requirement. (The raw
  snapshot does contain a few third-party classifications of this shape; the
  filter is what keeps them from being presented as free.)
- `is_usable_free()` counts `truly_free` and `trial_credits` only; expired
  tiers are never counted as usable.
- Provider entries distinguish `verified` (endpoint checked) from the tier
  claim; the UI shows both.

## Signup requirements

`no`, `registration`, `phone_verification`, `credit_card`, `api_key`,
`unknown`. The UI surfaces the catch ("needs a phone number", etc.) next to
every model, per the upstream project's core promise.

## Endpoint validation (SSRF hardening)

`validate_base_url()` is applied to every user-supplied or catalog base URL
before any request:

- must parse as an absolute URL with a host
- `https` is required for anything that is not loopback (`localhost`,
  `127.0.0.1`, `::1`)
- credentials embedded in URLs (`user:pass@`) are rejected outright; keys
  are configured separately

## Model entries

Each `(provider, model)` pair exposes: provider slug/name, free tier,
verified flag, signup requirement, model id, display name, context window,
kind (chat/embedding/etc.), vision support, and the effective request id
(`effective_id()` may differ from the display id for gateway providers).

## Known data notes

- The upstream README claims 79 providers / 470+ models; the embedded
  snapshot has 88 / 471. The snapshot is the newer, checked-in dataset; the
  discrepancy is a stale upstream claim, not missing data.
- Rate-limit strings are third-party reported and marked with their sources
  ("per third-party listings", "figures not published") where uncertain.