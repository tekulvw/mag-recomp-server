using RT.Models.MAG;
using Server.Medius;

// Invented accounts and characters in a temporary store; no client data or captures.
internal static partial class LeadershipProgressionChecks
{
    private sealed class PlainFileCommitter : ICharacterStoreCommitter
    { public void WriteAtomically(string path, byte[] contents) => File.WriteAllBytes(path, contents); }

    // A 2.12 client takes its in-match level, XP, skill points and leadership from the last 0x0267 record,
    // so an admitted 2.12 player is sent its current record at admission. A v1.0 session gets nothing new.
    public static void AdmissionRecord212() => WithDirectory(directory =>
    {
        var settings = Server.Medius.Program.Settings;
        uint previousProtocol = settings.MagProtocolVersion;
        try
        {
            foreach (uint protocol in new uint[] {1793, 1740})
            {
                settings.MagProtocolVersion = protocol;
                string path = Path.Combine(directory, $"characters-{protocol}.json");
                var store = new LocalCharacterStore(path, new PlainFileCommitter()) { ProgressionCatalog = Load(directory, Catalog()) };
                Create(store, "alpha", "Alpha");
                var published = new List<MagCharacterRecord>();
                WithAdmission(store, async (host, bridge, session) =>
                {
                    Check(session.WireProtocolVersion == protocol, "Synthetic session did not pin the protocol");
                    var request = new MagRetailJoinGameRequest { Preference = 1, Value = (uint)settings.MagGameType };
                    var reply = await host.JoinAsync(session, request, published.Add).WaitAsync(AdmissionTimeout);
                    Check(reply.Result == 0, $"protocol {protocol}: synthetic admission failed");
                }).GetAwaiter().GetResult();

                var stored = store.ReadForAccount("alpha").Single().ToRecord();
                if (protocol == 1740)
                {
                    Check(published.Count == 0, "A v1.0 admission published a character record");
                    continue;
                }
                Check(published.Count == 1, $"2.12 admission published {published.Count} records");
                var record = published[0];
                Check(record.AccountId == stored.AccountId && record.Level == stored.Level && record.Experience == stored.Experience &&
                    record.SkillPoints == stored.SkillPoints && record.LeadershipLevel == stored.LeadershipLevel,
                    "2.12 admission record is not the stored character");
                var session212 = new MagMlsSession();
                var wire = MagPluginRouting.ToMlsSession(new MagCharacterRecordNotification {Record = record}, 20231, session212).Payload;
                Check(wire[0] == 0x02 && wire[1] == 0x67, "2.12 admission record not written as 0x0267");
            }
        }
        finally { settings.MagProtocolVersion = previousProtocol; }
    });
}
