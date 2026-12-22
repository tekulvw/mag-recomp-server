using System;
using System.Collections.Generic;
using System.Linq;
using RT.Models.MAG;

namespace Server.Medius
{
    /// <summary>
    /// The boundary between a 2.12 (protocol 1793) MLS session and the gameplay lobby, which keeps the v1.0
    /// models. Requests are translated into the v1.0 classes before the lobby sees them, and everything the
    /// lobby sends back is translated into the 2.12 models before it is serialized. A v1.0 session never
    /// passes through here.
    /// </summary>
    /// <remarks>
    /// <para>2.12 renumbered its game types (<see cref="GameTypes"/>). Every mode mask (the join's first preference
    /// word, kind 1) sets bit i for 2.12 game type i, and every 18-slot array is indexed 2.12 type * 3 + faction
    /// (types 0..5, Training has no slots). The lobby keeps the v1.0 numbering (Sabotage 0, Acquisition 1,
    /// Domination 2, Suppression 3) and its 12-slot arrays, so both are translated through that one table. A mask
    /// that names several modes (Multiqueue; <see cref="MagV212Multiqueue"/> chooses one before the lobby sees it),
    /// or a mode with no lobby counterpart, cannot name one lobby game type: it becomes
    /// <see cref="UnmappedMode"/>, which the lobby refuses as a mode it does not serve.</para>
    /// <para>Escalation (2.12 type 1, mask <c>0x02</c>) has no v1.0 game type; the lobby calls it internal game
    /// type 4 (<see cref="MagMatchProfile.EscalationGameType"/>). Only an Escalation world writes it into its
    /// arrays, which then have a fifth row (15 slots, slots 12..14; <see cref="LobbySlots"/>). The v1.0 arrays
    /// keep 12 slots, so a v1.0 session never sees it, and this translation puts that row in 2.12 slots 3..5.</para>
    /// <para>Interdiction (2.12 type 3, mask <c>0x08</c>) uses internal type 5. Its opt-in world adds
    /// a sixth internal row, translated to native slots 9..11. Legacy Suppression keeps internal type 3.</para>
    /// <para>A join of kind 2 (by location) carries a location, not a mask; its value passes through untranslated
    /// so the lobby's refusal (any kind but 1: <c>preference_unsupported</c>, result 2) logs it as sent.</para>
    /// <para>Join 0x0012, response 0x0013 and cancel 0x0015 keep the v1.0 layouts. Status 0x0264 is filled from
    /// the v1.0 status: players in game, Shadow War score, queue size, minimum and maximum players per type, and
    /// queue-enabled per faction (the last three bools of a type's queue control row, which the client discards;
    /// <see cref="MagV212QueueControls"/> sends the ones it uses). Its other fields (each
    /// row's u16 and first bool, the control flags and the tail) are unknown and stay zero. The nine v1.0 contract
    /// owners have no known place among the fifteen 2.12 ones, so all fifteen say "no owner" (-1), as v1.0's 255
    /// does.</para>
    /// <para>A refused join is sent the 2.12 client's own code (<see cref="Result212Of"/>), never the lobby's
    /// result number: the lobby's 6 means "not now" (busy, starting or full), which 2.12 shows as "full".</para>
    /// <para>Join confirm 0x003B is never sent. The client only stores its mode mask and does not wait for it; the
    /// v1.0 server never sent 0x0039 either.</para>
    /// </remarks>
    public static class Mag212LobbyTranslation
    {
        /// <summary>The v1.0 game type given to a join whose 2.12 mask names no single mapped mode.</summary>
        public const uint UnmappedMode = uint.MaxValue;

        /// <summary>The 2.12 game types, by value, with their lobby game type (-1: none; 4 is the lobby's internal
        /// Escalation type, which v1.0 lacks). Values 0, 1 and 5 are confirmed by real joins (masks 0x01, 0x02 from
        /// the Escalation queue, and 0x20); the others follow the engine's enum order and player counts, so their
        /// mode is inferred.</summary>
        public static readonly IReadOnlyList<(int Value212, string EngineName, string Mode, int LegacyGameType, bool Confirmed)> GameTypes = new[]
        {
            (0, "GameType64", "Sabotage", 0, true),
            (1, "GameType_96_Sabotage", "Escalation", MagMatchProfile.EscalationGameType, true),
            (2, "GameType128", "Acquisition", 1, false),
            (3, "GameTypeInterdiction", "Interdiction", MagMatchProfile.InterdictionGameType, false),
            (4, "GameType256", "Domination", 2, false),
            (5, "GameTypeFactionExercise", "Suppression", 3, true),
            (6, "GameTypeTraining", "Training", -1, false)
        };
        /// <summary>2.12 game types with rows in the 18-slot arrays.</summary>
        public const int ArrayGameTypes = 6;
        /// <summary>Lobby game types with rows in the v1.0 12-slot arrays (Sabotage..Suppression).</summary>
        public const int LegacyGameTypes = 4;

        /// <summary>Slots in a lobby array (game type * 3 + faction) for a world serving <paramref name="gameType"/>:
        /// the v1.0 12, 15 for Escalation, or 18 for Interdiction.</summary>
        public static int LobbySlots(int gameType) => 3 * Math.Max(LegacyGameTypes, gameType + 1);

        /// <summary>The lobby game type a 2.12 join mask names, or <see cref="UnmappedMode"/>.</summary>
        public static uint GameTypeFromMask(uint mask)
        {
            if (mask == 0 || (mask & (mask - 1)) != 0) return UnmappedMode;
            int value = System.Numerics.BitOperations.TrailingZeroCount(mask);
            foreach (var type in GameTypes)
                if (type.Value212 == value && type.LegacyGameType >= 0) return (uint)type.LegacyGameType;
            return UnmappedMode;
        }

        /// <summary>The 2.12 game type of a lobby game type, or -1 when it has none.</summary>
        public static int GameType212Of(int legacyGameType)
        {
            foreach (var type in GameTypes)
                if (legacyGameType >= 0 && type.LegacyGameType == legacyGameType) return type.Value212;
            return -1;
        }

        /// <summary>Parses a 2.12 queue request (join, cancel or status) into the v1.0 class the lobby takes.
        /// False for every other message, which the session handler then sees as before.</summary>
        public static bool TryParseLobbyRequest(byte[] payload, int applicationId, out MagMessage lobbyRequest)
        {
            lobbyRequest = null;
            if (applicationId != 20231 || !MagMessageCodec.TryParseForProtocol(payload, applicationId, 1793, out var parsed)) return false;
            lobbyRequest = parsed switch
            {
                MagJoinGame212Request join => ToLobby(join),
                MagCancelJoin212Request cancel => new MagRetailCancelJoinRequest
                { RsaWords = (uint[])cancel.RsaWords.Clone(), TransactionId = cancel.TransactionId, PartyId = cancel.PartyId },
                MagServerStatus212Request status => new MagServerStatusRequest
                { RsaWords = (uint[])status.RsaWords.Clone(), TransactionId = status.TransactionId },
                _ => null
            };
            return lobbyRequest != null;
        }

        public static MagRetailJoinGameRequest ToLobby(MagJoinGame212Request join) => new MagRetailJoinGameRequest
        {
            RsaWords = (uint[])join.RsaWords.Clone(), TransactionId = join.TransactionId,
            Preference = join.Kind, Value = join.Kind == 1 ? GameTypeFromMask(join.Value0) : join.Value0, Value1 = join.Value1,
            ClientType = join.ClientType, PartyId = join.PartyId
        };

        /// <summary>The 2.12 form of a message the lobby sends to a 2.12 session. Messages whose layout
        /// the 2.12 codec already writes (the character record notification) pass unchanged.</summary>
        /// <param name="maximumPlayers">The most players a served mode admits, for the status reply.</param>
        public static MagMessage ToWire(MagMessage lobbyMessage, uint maximumPlayers = 0) => lobbyMessage switch
        {
            MagJoinGameResponse response => ToWire(response),
            MagRetailJoinGameUpdate update => ToWire(update),
            MagServerStatusResponse status => ToWire(status, maximumPlayers),
            null => throw new ArgumentNullException(nameof(lobbyMessage)),
            _ => lobbyMessage
        };

        /// <summary>The 2.12 result of a lobby answer: the code its refusal names, else the generic refusal
        /// (or the faction one for the lobby's faction result 4). Never "full" unless the refusal says so.</summary>
        public static MagJoinResult212 Result212Of(MagJoinGameResponse response) =>
            response.Result == 0 ? MagJoinResult212.Joined :
            response.Result212 ?? (response.Result == 4 ? MagJoinResult212.FactionNotSupported : MagJoinResult212.Failed);

        public static MagJoinGame212Response ToWire(MagJoinGameResponse response) => new MagJoinGame212Response
        {
            RsaWords = (uint[])response.RsaWords.Clone(), TransactionId = response.TransactionId,
            Result = (sbyte)Result212Of(response), MediusWorldUid = response.MediusWorldUid,
            ConnectionType = response.ConnectionType, AddressType = response.AddressType,
            ServerAddress = (byte[])response.ServerAddress.Clone(), ServerPort = response.ServerPort,
            WorldId = response.WorldId, AccessKey = (byte[])response.AccessKey.Clone(), Piuid = response.Piuid
        };

        public static MagJoinGame212Update ToWire(MagRetailJoinGameUpdate update)
        {
            // QueuedType is a game type: translated when it has a 2.12 value, else sent as it is.
            int queued = GameType212Of(update.QueuedType);
            return new MagJoinGame212Update
            {
                RsaWords = (uint[])update.RsaWords.Clone(), TransactionId = update.TransactionId,
                Success = update.Success, QueuedType = queued < 0 ? update.QueuedType : (sbyte)queued,
                QueueSizes = Slots(update.QueueSizes)
            };
        }

        public static MagServerStatus212Response ToWire(MagServerStatusResponse status, uint maximumPlayers)
        {
            var reply = new MagServerStatus212Response
            {
                RsaWords = (uint[])status.RsaWords.Clone(), TransactionId = status.TransactionId,
                Counters0 = Slots(status.PlayersInGame), Counters1 = Slots(status.ShadowWarScores), Counters2 = Slots(status.QueueSizes),
                ContractValues = Enumerable.Repeat((sbyte)-1, 15).ToArray()
            };
            int lobbyTypes = Math.Min(status.QueueEnabled.Length / 3, status.MinimumPlayers.Length);
            for (int legacy = 0; legacy < lobbyTypes; legacy++)
            {
                int type = GameType212Of(legacy);
                if (type < 0 || type >= ArrayGameTypes) continue;
                bool served = false;
                for (int faction = 0; faction < 3; faction++)
                {
                    bool enabled = status.QueueEnabled[legacy * 3 + faction];
                    reply.QueueControls[type].Flags[1 + faction] = enabled;
                    served |= enabled;
                }
                reply.Values174[type] = status.MinimumPlayers[legacy];
                if (served) reply.Values18c[type] = maximumPlayers;
            }
            return reply;
        }

        /// <summary>A lobby array (lobby type * 3 + faction: the v1.0 12 slots, or 15 with Escalation's row) in the
        /// 2.12 18-slot order (2.12 type * 3 + faction). Slots of 2.12 types with no lobby counterpart are zero.</summary>
        public static uint[] Slots(uint[] legacy)
        {
            var slots = new uint[ArrayGameTypes * 3];
            for (int legacyType = 0; legacyType < legacy.Length / 3; legacyType++)
            {
                int type = GameType212Of(legacyType);
                if (type < 0 || type >= ArrayGameTypes) continue;
                for (int faction = 0; faction < 3; faction++) slots[type * 3 + faction] = legacy[legacyType * 3 + faction];
            }
            return slots;
        }
    }
}
