package dev.ferrite.api.entity;

import dev.ferrite.api.FerriteRuntime;
import org.bukkit.permissions.PermissibleBase;
import org.bukkit.permissions.Permission;

/** A player's permissions: what plugins attached, then what the server itself decides. */
final class FerritePermissible extends PermissibleBase {

    private final FerriteRuntime runtime;
    private final PlayerState state;

    FerritePermissible(FerriteRuntime runtime, FerritePlayer player) {
        super(player);
        this.runtime = runtime;
        this.state = player.state();
        recalculatePermissions();
    }

    @Override
    public boolean hasPermission(String permission) {
        if (permission == null) {
            return false;
        }
        if (super.isPermissionSet(permission)) {
            return super.hasPermission(permission);
        }
        return runtime.permissionResolver()
                .hasPermission(state.name(), state.uniqueId(), state.op(), permission);
    }

    @Override
    public boolean hasPermission(Permission permission) {
        return permission != null && hasPermission(permission.getName());
    }

    @Override
    public synchronized void recalculatePermissions() {
        // The base class calls this from its constructor, before the runtime is known.
        if (runtime != null) {
            super.recalculatePermissions();
        }
    }
}
