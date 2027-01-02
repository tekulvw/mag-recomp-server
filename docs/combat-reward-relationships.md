# Combat reward relationships

An actor's assigned match side and faction are separate. Opposing teams can
share a faction, as in the supported two-sided Suppression configuration.
Combat reward relationships use the actual assigned side rather than the
faction, a fixed attacker/defender number or the mere existence of a player.

## Kills

An accepted lethal hit against a friendly registry bot retains its damage,
native death notification and friendly-kill statistic. It does not earn an
`EnemyKilled` receipt. The opposing-side case earns the existing bot-life
receipt even when the shooter and bot share a faction. Firearm and queued
grenade kills retain the same receipt identity and deduplication.

This change does not add a friendly-kill XP penalty or change damage amounts.
Any further penalty or damage-scaling policy requires its own supported event
rules and external configuration.

## Healing credit

Healing restores health independently of its reward eligibility. The existing
anti-farming gate resolves the patient's remembered **last attacker** and
suppresses teammate-healing credit only when that character is on the healer's
actual side. A same-faction opponent remains an opponent. A source object or
projectile handle does not substitute for the last-attacker character handle.

Lookup stays within the current world and resolves admitted humans and
represented bot characters. A retained dead bot is still a resolvable character;
removing it makes the remembered attacker unresolved. Unresolved attackers keep
the existing no-suppression behavior. This is a reward decision, not a change to
healing admission, amounts, timing, charges or range policy.

The healing effect was admitted between teammates, and permitted squad changes
retain each actor's assigned side. Reward conversion and quantities continue to
use external configuration; this fix adds no XP values or penalty policy.

## Verification limits

Critical synthetic tests exercise the native hit path for a friendly bot and a
same-faction opponent, including unchanged damage, death notifications,
statistics, the shared reward identity and repeated-hit deduplication. Healing
checks cover actual attacker relationships while retaining the health update.
These checks do not establish mixed-faction native acceptance or complete the
broader friendly-fire, repair and mounting audit. Those consumers need their own
source-grounded checks. Reward amounts remain in external configuration.
Live-match review and releases remain controlled by the human maintainer.

## Vehicle losses on protocol 1793

The worker advertises `vehicle_destroyed_rewards_v1` when configured to
support 1793. Horizon sends `vehicle_destroyed_rewards_enabled` only to
workers advertising it. Enabling it requires a 1793 session, application
20231 and a progression catalog for that application and protocol with
`table.Awards.EnemyVehicleDestroyed`. An absent optional award leaves it
off. Malformed amounts fail catalog loading. Keep the profile's matching
progression file, including its existing FRAGO coefficient, on Horizon.
The worker needs the mode's existing vehicle, damage and collision inputs.

Install Horizon readers first. Older workers receive no new field, and
older Horizon servers leave the feature off. Once a new receipt has been
stored, keep readers that recognize it. An older JSON ledger reader can
reject the entire ledger over an unknown reward kind.

### When credit is earned

On Acquisition, Domination and Interdiction ground updates, and on Domination
carrier updates, the first transition to critical damage or immediate death
stages a one-unit `enemy_vehicle_destroyed` receipt. The named attacker must
still be an admitted enemy character with an account. The hull needs no
riders. Later burn-out still runs the explosion and occupant damage. Each
eligible occupant kill earns its own receipt. Friendly hulls, hidden
vehicles and emplacements earn no vehicle XP. Neither Sabotage nor
Escalation has these hulls in the supported profiles.

On 1793, assigning the attacker's slot to another player or bot retires the
old claim. The original hull hit stays in the damage record. A subsequent
blast and the deaths of riders and bystanders have no attacker
(`u32::MAX`, encoded as `ffff` in the death notice). The replacement gets
neither kills nor friendly kills, and the rider's death does not count
as a suicide. An ownerless blast cannot revive a retired claim on another
vehicle. A fresh hit with an attacker can establish new ownership.
Repair, healing and revive credit treat a retired attacker as unresolved.

An armed charge still detonates after its planter leaves. On 1793 the worker
retires the planter at departure and again before assigning the slot. This
also clears delayed script callers and objective rewards. An Acquisition or
Domination blast can still destroy a vehicle and kill its occupants and
bystanders. Sabotage completes the objective without a structural damage
callback. Death or respawn within the original reservation keeps credit.
Command strikes and their gas pulses check the invoker's allocation as well
as the reservation. An unresolved Precision Strike cannot recover a caller
from a reused slot.

The timing and amount follow the 2.12 damage model's critical flag
transition, the ground and helicopter callbacks, and the enemy vehicle stat in
the 2.12 character stats and experience tables. The worker observes that
transition on its simulation update. Its combat FRAGO check uses the
attacker and hull positions against the current assignment when those
inputs exist. There is no inferred order from proximity alone.

### Settlement and verification

Look for `vehicle_destroyed_reward` in the recorded effects. Follow its
`vehicle-destroyed-` receipt to `progression_committed`. The acknowledgement
adds one to internal counter 18, which the 1793 adapter sends as stat 22 in
CharacterStats (0x0215), with the ordinary match XP change. Suppress a second
event increment of that counter for enabled recipients. Career snapshots
can read the same absolute total. Vehicle assists use a separate counter
and receipt. The usual bounded reward queue and final-sheet timing apply.
Synthetic checks cover the message and settlement. Client HUD presentation
still requires live review.
