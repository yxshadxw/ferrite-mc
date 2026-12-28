package io.papermc.paper.datacomponent.item.attribute;

import dev.ferrite.api.item.FerriteComponentValues;
import java.util.Map;
import net.kyori.adventure.text.ComponentLike;

/** Where the API gets the ways to show an attribute modifier from. */
public final class FerriteAttributeDisplays implements AttributeModifierDisplayBridge {

    public FerriteAttributeDisplays() {}

    @Override
    public AttributeModifierDisplay.Default reset() {
        return FerriteComponentValues.value(AttributeModifierDisplay.Default.class, Map.of());
    }

    @Override
    public AttributeModifierDisplay.Hidden hidden() {
        return FerriteComponentValues.value(AttributeModifierDisplay.Hidden.class, Map.of());
    }

    @Override
    public AttributeModifierDisplay.OverrideText override(ComponentLike text) {
        return FerriteComponentValues.value(
                AttributeModifierDisplay.OverrideText.class, Map.of("text", text.asComponent()));
    }
}
