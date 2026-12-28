package org.bukkit.craftbukkit.entity;

import org.bukkit.permissions.PermissibleBase;

/**
 * Where permission plugins look for what answers a player's permission checks: they put their own
 * {@link PermissibleBase} into {@code perm} by reflection. Nothing else of CraftBukkit is here.
 */
public abstract class CraftHumanEntity {

    protected PermissibleBase perm;
}
