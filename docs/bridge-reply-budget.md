# Bridge reply budget

Every reply from the gameplay worker to Horizon carries queued shared frames
for any ready recipient. That covers each world frame (20 per second) and each
event reply. Two budgets exist.

## Legacy shared budget (default)

A reply carries at most 128 messages (32 in a world of at most 8 players) and
24,000 payload bytes, and every recipient shares them. The drain gives each
recipient one frame per pass, so with 32 recipients each one receives at most
four frames per world frame, which is 80 per second when clients send no
events. Horizon refuses a reply above 128 messages, 24,000 payload bytes or
131,072 response bytes.

## Per-recipient budget (`--per-recipient-reply-budget`)

The worker flag gives each recipient its own allowance in every reply: up to
16 shared messages and 6,144 payload bytes. The reply as a whole carries up
to 1,024 messages and 262,144 payload bytes. Direct replies to an event keep
the legacy bound, and the round-robin order between recipients is unchanged. Direct
messages beyond it wait, see below.

With the flag, the worker advertises `reply_budget_per_recipient_v1` in its
`hello`. A Horizon that has seen that capability in the worker's latest
successful `hello` accepts replies and world frames up to 1,024 messages,
262,144 payload bytes and 1,048,576 response bytes. Without it, Horizon keeps
the legacy bounds. A Horizon that predates the capability refuses the larger
replies, so deploy Horizon before turning the flag on. A restarted worker
answers a new `hello`, and its capabilities set the bounds from then on. A
world subscription keeps the bounds that were in force when it opened.

## Direct messages that do not fit

Scoreboard rows, revive notices and event answers are direct messages: a tick
or event addresses them to players itself. A scoreboard row goes to every
connected player, so 32 players take 128 messages for four rows. A human's
rocket among five bots, three players killed by a player in one tick, or five
players leaving the map together makes more.

Direct messages of one reply that exceed the legacy bound (128 messages, or
32 in a small world, and 24,000 bytes) wait in their recipients' queues. They
leave in world frames, from the same one on, within the ordinary budget: up to
16 per recipient and frame with `--per-recipient-reply-budget`, otherwise an
equal share of 128. The deaths themselves are applied once, in their own tick.

A recipient gets no newer row, update or notice before its waiting ones, so its
order does not change. Only answers about the moment go ahead: time and ping
answers, which would set the client's clock or latency wrong if they waited,
and on the results screen the updates a client asks for again, which carry
their sequence number.

Event replies do not carry waiting messages, because Horizon reads them from
another connection than world frames and may route the two in either order. A
scoreboard row holds a total and no sequence number, so an older one arriving
last would leave the scoreboard wrong until the next change. (A world without
a tick has event replies only and uses those.)

The event log names each overflow (`direct_replies_deferred`), and messages of
one that are for nobody in the world any more
(`direct_replies_without_recipient`). At most 2,048
messages wait for one player, far more than one death of every character in a
world makes. A player who reaches that is released like one whose shared
queue is full, after a `direct_replies_full` record.

## 2.12 worlds: what the conversion adds

The engine fills a reply before its messages take their 2.12 form, which can be
more: each player's final sheet joins its CharacterStatsComplete, and a
GameInfo becomes several messages. What exceeds the bound after the conversion
waits (`v212_reply_surplus` in the event log) and goes first in the next world
frame. The recipient's later messages follow behind it, except time and ping
answers, and the engine leaves room for what waits.

## Measured effect

Headless sims on private inputs at authored capacity, with 32 observers and
no client events, so world frames alone drain the queues. Other settings:
900 simulated seconds, Apple M4 Pro, `nice -n 15`, one sim at a time.

| World | Flags | Evicted | Deepest queue (frames) | Per-recipient messages/s | Per-recipient KB/s | Drain mean (ms) | Tick mean / p99 (ms) |
|---|---|---|---|---|---|---|---|
| Acquisition 128 | neither | all 32 at 2.1 s | 512 (bound) | - | - | - | - |
| Acquisition 128 | coalescing only | all 32 at 2.0 s | 512 (bound) | - | - | - | - |
| Acquisition 128 | budget only | all 32 at 96.9 s | 512 (bound) | - | - | - | - |
| Acquisition 128 | both | none | 18 | 24 | 3.3 | 0.25 | 2.04 / 6.21 |
| Domination 256 | neither | all 32 at 1.9 s | 768 (bound) | - | - | - | - |
| Domination 256 | coalescing only | all 32 at 1.8 s | 768 (bound) | - | - | - | - |
| Domination 256 | budget only | all 32 at 2.3 s | 768 (bound) | - | - | - | - |
| Domination 256 | both | none | 53 | 31 | 6.5 | 0.52 | 6.96 / 12.06 |

The two flags are needed together. With the budget alone, a recipient
drains 16 frames per world frame (320 per second), but unjoined bot movement
offers it more: 96 bots at 4 updates per second (384) in Acquisition, and
about 880 in Domination. With joining alone, the four frames per world frame
cannot get through the joiner's creation snapshots, which do not join.

## Status

Opt-in. Pair it with `--coalesce-character-replication`
([character-replication-coalescing.md](character-replication-coalescing.md))
for 128- and 256-character worlds on the test server first.
