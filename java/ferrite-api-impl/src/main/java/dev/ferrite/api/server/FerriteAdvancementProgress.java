package dev.ferrite.api.server;

import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import dev.ferrite.api.entity.FerriteEntity;
import java.util.Collection;
import java.util.Date;
import java.util.HashSet;
import java.util.Set;
import java.util.UUID;
import org.bukkit.advancement.Advancement;
import org.bukkit.advancement.AdvancementProgress;

/** What a player has of an advancement, asked for anew each time. */
public final class FerriteAdvancementProgress implements AdvancementProgress {

    private final UUID player;
    private final Advancement advancement;

    public FerriteAdvancementProgress(UUID player, Advancement advancement) {
        this.player = player;
        this.advancement = advancement;
    }

    private JsonObject request() {
        JsonObject request = new JsonObject();
        request.addProperty("uuid", player.toString());
        request.addProperty("id", advancement.getKey().toString());
        return request;
    }

    private Set<String> awarded() {
        Set<String> names = new HashSet<>();
        if (FerriteEntity.ask("player.advancement", request()) instanceof JsonArray owned) {
            for (JsonElement name : owned) {
                names.add(name.getAsString());
            }
        }
        return names;
    }

    private boolean change(String criterion, boolean take) {
        if (!advancement.getCriteria().contains(criterion)) {
            return false;
        }
        JsonObject request = request();
        request.addProperty("criterion", criterion);
        request.addProperty("take", take);
        return FerriteEntity.ask("player.advancement_change", request).getAsBoolean();
    }

    @Override
    public Advancement getAdvancement() {
        return advancement;
    }

    @Override
    public boolean isDone() {
        Set<String> awarded = awarded();
        var groups = advancement.getRequirements().getRequirements();
        return !groups.isEmpty()
                && groups.stream().allMatch(group ->
                        group.getRequiredCriteria().stream().anyMatch(awarded::contains));
    }

    @Override
    public boolean awardCriteria(String criterion) {
        return change(criterion, false);
    }

    @Override
    public boolean revokeCriteria(String criterion) {
        return change(criterion, true);
    }

    /** The server does not keep when; what was awarded has the date 0. */
    @Override
    public Date getDateAwarded(String criterion) {
        return awarded().contains(criterion) ? new Date(0) : null;
    }

    @Override
    public Collection<String> getRemainingCriteria() {
        Set<String> awarded = awarded();
        return advancement.getCriteria().stream()
                .filter(name -> !awarded.contains(name))
                .toList();
    }

    @Override
    public Collection<String> getAwardedCriteria() {
        Set<String> awarded = awarded();
        return advancement.getCriteria().stream().filter(awarded::contains).toList();
    }
}
