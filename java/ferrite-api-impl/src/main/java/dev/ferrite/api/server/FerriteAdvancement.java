package dev.ferrite.api.server;

import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import dev.ferrite.api.item.FerriteItemNbt;
import io.papermc.paper.advancement.AdvancementDisplay;
import java.util.ArrayList;
import java.util.Collection;
import java.util.List;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.serializer.gson.GsonComponentSerializer;
import org.bukkit.NamespacedKey;
import org.bukkit.advancement.Advancement;
import org.bukkit.advancement.AdvancementRequirement;
import org.bukkit.advancement.AdvancementRequirements;
import org.bukkit.inventory.ItemStack;

/** An advancement of a data pack. */
final class FerriteAdvancement implements Advancement {

    private final Advancements others;
    private final NamespacedKey key;
    private final String parent;
    private final List<String> criteria;
    private final AdvancementRequirements requirements;
    private final AdvancementDisplay display;

    FerriteAdvancement(Advancements others, NamespacedKey key, JsonObject data) {
        this.others = others;
        this.key = key;
        this.parent = data.get("parent") instanceof JsonElement id && id.isJsonPrimitive() ? id.getAsString() : null;
        this.criteria = names(data.get("criteria"));
        List<AdvancementRequirement> groups = new ArrayList<>();
        data.getAsJsonArray("requirements").forEach(group -> groups.add(new Group(names(group))));
        this.requirements = new Groups(List.copyOf(groups));
        this.display = data.get("display") instanceof JsonObject shown ? new Display(shown) : null;
    }

    private static List<String> names(JsonElement array) {
        return array.getAsJsonArray().asList().stream().map(JsonElement::getAsString).toList();
    }

    @Override
    public NamespacedKey getKey() {
        return key;
    }

    @Override
    public Collection<String> getCriteria() {
        return criteria;
    }

    @Override
    public AdvancementRequirements getRequirements() {
        return requirements;
    }

    @Override
    public AdvancementDisplay getDisplay() {
        return display;
    }

    @Override
    public Component displayName() {
        return display == null ? Component.text(key.toString()) : display.displayName();
    }

    @Override
    public Advancement getParent() {
        return parent == null ? null : others.known().get(parent);
    }

    @Override
    public Collection<Advancement> getChildren() {
        String id = key.toString();
        return others.known().values().stream()
                .filter(other -> id.equals(other.parent))
                .map(Advancement.class::cast)
                .toList();
    }

    @Override
    public Advancement getRoot() {
        Advancement root = this;
        while (root.getParent() != null) {
            root = root.getParent();
        }
        return root;
    }

    @Override
    public boolean equals(Object other) {
        return other instanceof Advancement advancement && key.equals(advancement.getKey());
    }

    @Override
    public int hashCode() {
        return key.hashCode();
    }

    @Override
    public String toString() {
        return "FerriteAdvancement{" + key + "}";
    }

    private record Groups(List<AdvancementRequirement> getRequirements) implements AdvancementRequirements {}

    private record Group(List<String> getRequiredCriteria) implements AdvancementRequirement {
        @Override
        public boolean isStrict() {
            return getRequiredCriteria.size() == 1;
        }
    }

    private static final class Display implements AdvancementDisplay {
        private final JsonObject data;

        Display(JsonObject data) {
            this.data = data;
        }

        private boolean flag(String name, boolean otherwise) {
            return data.has(name) ? data.get(name).getAsBoolean() : otherwise;
        }

        private Component text(String name) {
            return data.has(name)
                    ? GsonComponentSerializer.gson().deserializeFromTree(data.get(name))
                    : Component.empty();
        }

        @Override
        public Frame frame() {
            Frame frame = data.has("frame") ? Frame.NAMES.value(data.get("frame").getAsString()) : null;
            return frame == null ? Frame.TASK : frame;
        }

        @Override
        public Component title() {
            return text("title");
        }

        @Override
        public Component description() {
            return text("description");
        }

        @Override
        public ItemStack icon() {
            if (!(data.get("icon") instanceof JsonObject icon)) {
                return ItemStack.empty();
            }
            JsonObject whole = icon.deepCopy();
            if (!whole.has("count")) {
                whole.addProperty("count", 1);
            }
            return FerriteItemNbt.decodeItemJson(whole);
        }

        @Override
        public boolean doesShowToast() {
            return flag("show_toast", true);
        }

        @Override
        public boolean doesAnnounceToChat() {
            return flag("announce_to_chat", true);
        }

        @Override
        public boolean isHidden() {
            return flag("hidden", false);
        }

        @Override
        public NamespacedKey backgroundPath() {
            return data.has("background")
                    ? NamespacedKey.fromString(data.get("background").getAsString())
                    : null;
        }

        @Override
        public Component displayName() {
            Component title = title();
            Component details = title.append(Component.newline()).append(description()).color(frame().color());
            return Component.text("[")
                    .append(title.hoverEvent(details))
                    .append(Component.text("]"))
                    .color(frame().color());
        }
    }
}
