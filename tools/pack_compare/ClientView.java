// What an official 26.3 client makes of the registries and tags a server sent it: the packets that
// capture.py kept go through the game's own client-side loader, and every entry that came with data
// is written back as JSON. Runs locally against the user's server jar; the output is not committed.
import com.google.gson.*;
import com.mojang.serialization.*;
import io.netty.buffer.Unpooled;
import java.nio.file.*;
import java.util.*;
import net.minecraft.SharedConstants;
import net.minecraft.core.*;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.network.FriendlyByteBuf;
import net.minecraft.network.protocol.common.ClientboundUpdateTagsPacket;
import net.minecraft.network.protocol.configuration.ClientboundRegistryDataPacket;
import net.minecraft.resources.*;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.packs.PackType;
import net.minecraft.server.packs.repository.ServerPacksSource;
import net.minecraft.server.packs.resources.MultiPackResourceManager;
import net.minecraft.tags.TagNetworkSerialization.NetworkPayload;

public final class ClientView {
    @SuppressWarnings({"unchecked", "rawtypes"})
    public static void main(String[] args) throws Exception {
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
        for (int i = 0; i + 1 < args.length; i += 2) {
            view(Path.of(args[i]), Path.of(args[i + 1]));
        }
    }

    @SuppressWarnings({"unchecked", "rawtypes"})
    private static void view(Path in, Path out) throws Exception {
        Map<ResourceKey<? extends Registry<?>>, List<RegistrySynchronization.PackedRegistryEntry>> entries = new LinkedHashMap<>();
        List<Map<ResourceKey<? extends Registry<?>>, NetworkPayload>> tags = new ArrayList<>();
        for (JsonElement packet : JsonParser.parseString(Files.readString(in)).getAsJsonArray()) {
            String kind = packet.getAsJsonArray().get(0).getAsString();
            var body = new FriendlyByteBuf(Unpooled.wrappedBuffer(HexFormat.of().parseHex(packet.getAsJsonArray().get(1).getAsString())));
            if (kind.equals("registry_data")) {
                var data = ClientboundRegistryDataPacket.STREAM_CODEC.decode(body);
                entries.put(data.registry(), data.entries());
            } else if (kind.endsWith("update_tags")) {
                tags.add(ClientboundUpdateTagsPacket.STREAM_CODEC.decode(body).tags());
            } else {
                continue;
            }
            if (body.isReadable()) throw new IllegalStateException(kind + " has bytes left");
        }
        Map<ResourceKey<? extends Registry<?>>, RegistryDataLoader.NetworkedRegistryData> network = new HashMap<>();
        entries.forEach((key, list) -> network.put(key, new RegistryDataLoader.NetworkedRegistryData(list, tags.get(0).getOrDefault(key, NetworkPayload.EMPTY))));
        List<HolderLookup.RegistryLookup<?>> known = new ArrayList<>();
        // The client's tags for built-in registries, so that references to them hold.
        for (Registry registry : BuiltInRegistries.REGISTRY) {
            NetworkPayload payload = tags.get(0).get(registry.key());
            known.add(payload == null ? registry : registry.prepareTagReload(payload.resolve(registry)).lookup());
        }
        var vanilla = new MultiPackResourceManager(PackType.SERVER_DATA, List.of(ServerPacksSource.createVanillaPackSource().fullResources()));
        RegistryAccess.Frozen loaded = RegistryDataLoader.load(network, vanilla, known, RegistryDataLoader.SYNCHRONIZED_REGISTRIES, Runnable::run).join();
        List<Registry<?>> everything = new ArrayList<>();
        BuiltInRegistries.REGISTRY.forEach(everything::add);
        loaded.registries().forEach(entry -> everything.add(entry.value()));
        RegistryOps<JsonElement> ops = RegistryOps.create(JsonOps.INSTANCE, new RegistryAccess.ImmutableRegistryAccess(everything));

        JsonObject result = new JsonObject();
        JsonObject registries = new JsonObject();
        for (var data : new ArrayList<RegistryDataLoader.RegistryData>((List) RegistryDataLoader.SYNCHRONIZED_REGISTRIES)) {
            Registry registry = loaded.lookupOrThrow((ResourceKey) data.key());
            JsonObject values = new JsonObject();
            for (var entry : entries.get(data.key())) {
                if (entry.data().isEmpty()) {
                    values.add(entry.id().toString(), JsonNull.INSTANCE);
                    continue;
                }
                Object value = registry.getValue(entry.id());
                DataResult<JsonElement> written = data.elementCodec().encodeStart(ops, value);
                values.add(entry.id().toString(), written.result().orElseGet(() -> new JsonPrimitive("cannot be written: " + written.error())));
            }
            registries.add(data.key().identifier().toString(), values);
        }
        result.add("registries", registries);
        JsonArray all = new JsonArray();
        for (var update : tags) {
            JsonObject one = new JsonObject();
            TreeMap<String, Map.Entry<ResourceKey<? extends Registry<?>>, NetworkPayload>> sorted = new TreeMap<>();
            for (var entry : update.entrySet()) sorted.put(entry.getKey().identifier().toString(), entry);
            for (var registry : sorted.entrySet()) {
                var payload = registry.getValue();
                Registry values = (Registry) everything.stream().filter(r -> r.key().equals(payload.getKey())).findFirst().orElseThrow();
                JsonObject named = new JsonObject();
                for (var tag : new TreeMap<>(payload.getValue().tags()).entrySet()) {
                    TreeSet<String> members = new TreeSet<>();
                    tag.getValue().forEach((int id) -> members.add(values.getKey(values.byIdOrThrow(id)).toString()));
                    JsonArray list = new JsonArray();
                    members.forEach(list::add);
                    named.add(tag.getKey().toString(), list);
                }
                one.add(registry.getKey(), named);
            }
            all.add(one);
        }
        result.add("tags", all);
        Files.writeString(out, new GsonBuilder().setPrettyPrinting().serializeNulls().create().toJson(result));
    }
}
