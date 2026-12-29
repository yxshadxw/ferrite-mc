package io.papermc.paper.datacomponent.item.consumable;

import dev.ferrite.api.item.FerriteComponentValues;
import io.papermc.paper.registry.set.RegistryKeySet;
import java.util.List;
import java.util.Map;
import net.kyori.adventure.key.Key;
import org.bukkit.potion.PotionEffect;
import org.bukkit.potion.PotionEffectType;

/** Where the API gets the effects of consumed items from. */
public final class FerriteConsumableTypes implements ConsumableTypesBridge {

    public FerriteConsumableTypes() {}

    @Override
    public ConsumeEffect.ApplyStatusEffects applyStatusEffects(List<PotionEffect> effects, float probability) {
        return FerriteComponentValues.value(
                ConsumeEffect.ApplyStatusEffects.class,
                Map.of("effects", List.copyOf(effects), "probability", probability));
    }

    @Override
    public ConsumeEffect.RemoveStatusEffects removeStatusEffects(RegistryKeySet<PotionEffectType> effects) {
        return FerriteComponentValues.value(
                ConsumeEffect.RemoveStatusEffects.class, Map.of("removeEffects", effects));
    }

    @Override
    public ConsumeEffect.ClearAllStatusEffects clearAllStatusEffects() {
        return FerriteComponentValues.value(ConsumeEffect.ClearAllStatusEffects.class, Map.of());
    }

    @Override
    public ConsumeEffect.PlaySound playSoundEffect(Key sound) {
        return FerriteComponentValues.value(ConsumeEffect.PlaySound.class, Map.of("sound", sound));
    }

    @Override
    public ConsumeEffect.TeleportRandomly teleportRandomlyEffect(float diameter, boolean directional) {
        return FerriteComponentValues.value(
                ConsumeEffect.TeleportRandomly.class,
                Map.of("diameter", diameter, "directionalParticles", directional));
    }
}
