package io.papermc.paper.datacomponent.item.blocksattacks;

import dev.ferrite.api.item.FerriteComponentValues;
import java.util.Map;

/** Where the API gets the parts of the shield component from. */
public final class FerriteBlocksAttacks implements BlocksAttacksBridge {

    public FerriteBlocksAttacks() {}

    @Override
    public DamageReduction.Builder blocksAttacksDamageReduction() {
        return FerriteComponentValues.builder(DamageReduction.Builder.class, DamageReduction.class, Map.of());
    }

    @Override
    public ItemDamageFunction.Builder blocksAttacksItemDamageFunction() {
        return FerriteComponentValues.builder(
                ItemDamageFunction.Builder.class, ItemDamageFunction.class, Map.of());
    }
}
