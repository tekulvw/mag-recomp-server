# Retail 2.12 ribbons and medals

## Scope and evidence

Use only the 1793 client. The 2.12 scripts/character_awards.zpr (33,908 bytes,
SHA-256 `6300445245fe1c2552b0099c3a98cc3ba9e473e0fe23466512ce45b122177bf6`)
has 66 named medals and 48 named ribbons. Numbered empty entries matter.
Keep group-local indices, name keys, statistic tokens, values and CashAward.
There is no per-entry XP field. Mode restrictions inferred from the statistic
name must not turn generic statistics into mode-specific ones.

The 2.12 mage_g.elf (SHA-256
`705a6ec6a25458b2401b869e75e2904597304e2c06d9534a171a1dcd54aca2b3`)
contains CharacterGameAwards and CharacterMedalAwards vtables at
0x1571b88 and 0x1571bb0. Both point to the same two codec functions.
The lobby also has a MagAwardsBlobQuery (0x1573120). These are separate
leads for Escalation Q9. A stat update alone is insufficient evidence for
either an award announcement or a service record.

## Integration plan

* Extract the table offline. Join by exact 2.12 stat token, never display
  order. Keep the catalog private and require explicit configuration.
* Evaluate the character's final match counters for ribbons. Supply career
  totals and prior medals separately. Treat a threshold as one award per
  match or one per career unless the client or table establishes repetition.
* Bind earned counts and cash to durable character reward identity so that
  retries cannot pay twice. Keep protocol 1740 and unconfigured worlds unchanged.
* Check the two gameplay readers and the lobby query independently. Do not
  fill unknown fields with invented player progress.

Synthetic tests can establish evaluator, storage and encoding behavior.
Retail display and timing require a maintained live-match check in each mode.
