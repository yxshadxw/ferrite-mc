package dev.ferrite.api.entity;

import dev.ferrite.api.block.FerriteBlockData;
import dev.ferrite.api.item.FerriteComponentCodec;
import dev.ferrite.api.item.FerriteItemTree;
import io.papermc.paper.math.Rotations;
import java.lang.reflect.Type;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import org.bukkit.Color;
import org.bukkit.DyeColor;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.block.BlockFace;
import org.bukkit.block.data.BlockData;
import org.bukkit.entity.Entity;
import org.bukkit.util.EulerAngle;
import org.bukkit.util.Vector;

/**
 * The methods of entities that read or write one field of the saved data. The type of the value
 * comes from the method.
 */
final class EntityFields {

    private EntityFields() {}

    /**
     * {@code Type: getter setter field, …}. A dash stands for no method, {@code !} before a field
     * for a flag that means the opposite, {@code #} for a number that counts the constants of an
     * enum, and {@code =} for the value when the field is not there.
     */
    private static final String TABLE =
            """
            Entity: getFireTicks setFireTicks Fire, isVisualFire setVisualFire HasVisualFire, getVisualFire - HasVisualFire, \
            getFreezeTicks setFreezeTicks TicksFrozen, isMarkedInvulnerable setInvulnerable Invulnerable, \
            isSilent setSilent Silent, hasGravity setGravity !NoGravity, isGlowing setGlowing Glowing, \
            isCustomNameVisible setCustomNameVisible CustomNameVisible, isOnGround - OnGround, \
            getPortalCooldown setPortalCooldown PortalCooldown, getFallDistance setFallDistance fall_distance, \
            getTicksLived setTicksLived ferrite.TickCount
            LivingEntity: getAbsorptionAmount setAbsorptionAmount AbsorptionAmount, getRemainingAir setRemainingAir Air, \
            getNoDamageTicks setNoDamageTicks invulnerable_time, getNoActionTicks setNoActionTicks ferrite.NoActionTime, \
            getCanPickupItems setCanPickupItems CanPickUpLoot, getRemoveWhenFarAway setRemoveWhenFarAway !PersistenceRequired, \
            hasAI setAI !NoAI, isGliding setGliding FallFlying
            Mob: isLeftHanded setLeftHanded LeftHanded, getSeed setSeed DeathLootTableSeed
            Ageable: getAge setAge Age, getAgeLock setAgeLock AgeLocked
            Tadpole: getAge setAge Age, getAgeLock setAgeLock AgeLocked
            Animals: getLoveModeTicks setLoveModeTicks InLove, isLoveMode - InLove, getBreedCause setBreedCause LoveCause
            Tameable: getOwnerUniqueId - Owner
            Sittable: isSitting setSitting Sitting
            Bucketable: isFromBucket setFromBucket FromBucket
            CollarColorable: getCollarColor setCollarColor CollarColor
            Shearable: isSheared setSheared Sheared
            Bogged: isSheared setSheared sheared
            Item: getItemStack setItemStack Item, getPickupDelay setPickupDelay PickupDelay, \
            isUnlimitedLifetime setUnlimitedLifetime ferrite.UnlimitedLifetime, getOwner setOwner Owner, \
            getThrower setThrower Thrower, canMobPickup setCanMobPickup ferrite.CanMobPickup=1, \
            canPlayerPickup setCanPlayerPickup ferrite.CanPlayerPickup=1, willAge setWillAge ferrite.WillAge=1, \
            getHealth setHealth Health
            Projectile: getOwnerUniqueId - Owner, hasLeftShooter setHasLeftShooter LeftOwner, \
            hasBeenShot setHasBeenShot HasBeenShot
            ThrowableProjectile: getItem setItem Item
            SizedFireball: getDisplayItem setDisplayItem Item
            AbstractArrow: getDamage setDamage damage, getPierceLevel setPierceLevel PierceLevel, \
            isCritical setCritical crit, getItem setItem item, getItemStack setItemStack item, \
            getWeapon setWeapon weapon, isInBlock - inGround, getPickupStatus setPickupStatus pickup#, \
            getLifetimeTicks setLifetimeTicks life, getKnockbackStrength setKnockbackStrength ferrite.punch
            SpectralArrow: getGlowingTicks setGlowingTicks Duration
            Trident: hasDealtDamage setHasDealtDamage DealtDamage
            Fireball: getYield setYield ExplosionPower
            WitherSkull: isCharged setCharged dangerous
            Display: getBillboard setBillboard billboard, getInterpolationDuration setInterpolationDuration interpolation_duration, \
            getInterpolationDelay setInterpolationDelay start_interpolation, \
            getTeleportDuration setTeleportDuration teleport_duration, getViewRange setViewRange view_range, \
            getShadowRadius setShadowRadius shadow_radius, getShadowStrength setShadowStrength shadow_strength, \
            getDisplayWidth setDisplayWidth width, getDisplayHeight setDisplayHeight height
            TextDisplay: text text text, getLineWidth setLineWidth line_width, \
            getBackgroundColor setBackgroundColor background, getTextOpacity setTextOpacity text_opacity, \
            isShadowed setShadowed shadow, isSeeThrough setSeeThrough see_through, \
            isDefaultBackground setDefaultBackground default_background, getAlignment setAlignment alignment
            ItemDisplay: getItemStack setItemStack item, getItemDisplayTransform setItemDisplayTransform item_display
            BlockDisplay: getBlock setBlock block_state
            Interaction: getInteractionWidth setInteractionWidth width, getInteractionHeight setInteractionHeight height, \
            isResponsive setResponsive response
            ArmorStand: isVisible setVisible !Invisible, isSmall setSmall Small, hasArms setArms ShowArms, \
            hasBasePlate setBasePlate !NoBasePlate, isMarker setMarker Marker, \
            getHeadPose setHeadPose Pose.Head, getBodyPose setBodyPose Pose.Body, \
            getLeftArmPose setLeftArmPose Pose.LeftArm, getRightArmPose setRightArmPose Pose.RightArm, \
            getLeftLegPose setLeftLegPose Pose.LeftLeg, getRightLegPose setRightLegPose Pose.RightLeg, \
            getHeadRotations setHeadRotations Pose.Head, getBodyRotations setBodyRotations Pose.Body, \
            getLeftArmRotations setLeftArmRotations Pose.LeftArm, getRightArmRotations setRightArmRotations Pose.RightArm, \
            getLeftLegRotations setLeftLegRotations Pose.LeftLeg, getRightLegRotations setRightLegRotations Pose.RightLeg
            Mannequin: isImmovable setImmovable immovable, getDescription setDescription description, \
            getMainHand setMainHand main_hand, getProfile setProfile profile
            ItemFrame: getItem setItem Item, getItemDropChance setItemDropChance ItemDropChance, \
            getRotation setRotation ItemRotation#, isVisible setVisible !Invisible, isFixed setFixed Fixed
            Painting: getArt - variant
            FallingBlock: getBlockData setBlockData BlockState, getDropItem setDropItem DropItem, \
            getCancelDrop setCancelDrop CancelDrop, canHurtEntities setHurtEntities HurtEntities, \
            getDamagePerBlock setDamagePerBlock FallHurtAmount, getMaxDamage setMaxDamage FallHurtMax
            TNTPrimed: getFuseTicks setFuseTicks fuse, getBlockData setBlockData block_state, \
            getYield setYield explosion_power=4
            ExperienceOrb: getExperience setExperience Value, getCount setCount Count
            Firework: getItem setItem FireworksItem, getTicksFlown setTicksFlown Life, \
            getTicksToDetonate setTicksToDetonate LifeTime, isShotAtAngle setShotAtAngle ShotAtAngle
            AreaEffectCloud: getDuration setDuration Duration, getWaitTime setWaitTime WaitTime, \
            getReapplicationDelay setReapplicationDelay ReapplicationDelay, getDurationOnUse setDurationOnUse DurationOnUse, \
            getRadius setRadius Radius, getRadiusOnUse setRadiusOnUse RadiusOnUse, \
            getRadiusPerTick setRadiusPerTick RadiusPerTick, getOwnerUniqueId setOwnerUniqueId Owner, \
            getColor setColor potion_contents.custom_color, getBasePotionType setBasePotionType potion_contents.potion
            EnderCrystal: isShowingBottom setShowingBottom ShowBottom, getBeamTarget setBeamTarget beam_target
            EnderSignal: getItem setItem Item
            EvokerFangs: getAttackDelay setAttackDelay Warmup
            OminousItemSpawner: getItem setItem item, getSpawnItemAfterTicks setSpawnItemAfterTicks spawn_item_after_ticks
            Minecart: getDisplayBlockData setDisplayBlockData DisplayState, getDisplayBlockOffset setDisplayBlockOffset DisplayOffset
            CommandMinecart: getCommand setCommand Command
            HopperMinecart: isEnabled setEnabled Enabled
            PoweredMinecart: getFuel setFuel Fuel, getPushX setPushX PushX, getPushZ setPushZ PushZ
            ExplosiveMinecart: getFuseTicks setFuseTicks fuse, getYield setYield explosion_power=4, \
            getExplosionSpeedFactor setExplosionSpeedFactor explosion_speed_factor=1
            Allay: getDuplicationCooldown setDuplicationCooldown DuplicationCooldown
            Axolotl: getVariant setVariant Variant#
            Bat: isAwake setAwake !BatFlags
            Bee: hasNectar setHasNectar HasNectar, hasStung setHasStung HasStung, getHive setHive hive_pos, \
            getFlower setFlower flower_pos, getCannotEnterHiveTicks setCannotEnterHiveTicks CannotEnterHiveTicks, \
            getCropsGrownSincePollination setCropsGrownSincePollination CropsGrownSincePollination, \
            getTicksSincePollination setTicksSincePollination TicksSincePollination, \
            getTimeSinceSting setTimeSinceSting ferrite.TicksSinceSting
            Cat: getCatType setCatType variant, getSoundVariant setSoundVariant sound_variant
            Chicken: getVariant setVariant variant, getSoundVariant setSoundVariant sound_variant, \
            isChickenJockey setIsChickenJockey IsChickenJockey, getEggLayTime setEggLayTime EggLayTime
            Cow: getVariant setVariant variant, getSoundVariant setSoundVariant sound_variant
            Pig: getVariant setVariant variant, getSoundVariant setSoundVariant sound_variant
            Frog: getVariant setVariant variant
            ZombieNautilus: getVariant setVariant variant
            Wolf: getVariant setVariant variant, getSoundVariant setSoundVariant sound_variant
            Creeper: isPowered setPowered powered, getMaxFuseTicks setMaxFuseTicks Fuse, \
            getExplosionRadius setExplosionRadius ExplosionRadius, isIgnited setIgnited ignited
            Dolphin: getMoistness setMoistness Moistness, hasFish setHasFish GotFish
            EnderDragon: getPhase setPhase DragonPhase#, getDeathAnimationTicks - DragonDeathTime
            Enderman: getCarriedBlock setCarriedBlock carriedBlockState
            Endermite: getLifetimeTicks setLifetimeTicks Lifetime
            Fox: getFoxType setFoxType Type, isCrouching setCrouching Crouching, isSleeping setSleeping Sleeping
            Ghast: getExplosionPower setExplosionPower ExplosionPower
            GlowSquid: getDarkTicksRemaining setDarkTicksRemaining DarkTicksRemaining
            Goat: hasLeftHorn setLeftHorn HasLeftHorn, hasRightHorn setRightHorn HasRightHorn, \
            isScreaming setScreaming IsScreamingGoat
            Hoglin: isImmuneToZombification setImmuneToZombification IsImmuneToZombification, \
            isAbleToBeHunted setIsAbleToBeHunted !CannotBeHunted, getConversionTime setConversionTime TimeInOverworld
            PiglinAbstract: isImmuneToZombification setImmuneToZombification IsImmuneToZombification, \
            getConversionTime setConversionTime TimeInOverworld
            Piglin: isAbleToHunt setIsAbleToHunt !CannotHunt
            IronGolem: isPlayerCreated setPlayerCreated PlayerCreated
            AbstractHorse: getDomestication setDomestication Temper, isEatingHaystack setEatingHaystack EatingHaystack, \
            isTamed setTamed Tame
            ChestedHorse: isCarryingChest setCarryingChest ChestedHorse
            Llama: getColor setColor Variant#, getStrength setStrength Strength
            SkeletonHorse: isTrapped setTrapped SkeletonTrap, getTrapTime setTrapTime SkeletonTrapTime
            MushroomCow: getVariant setVariant Type
            Ocelot: isTrusting setTrusting Trusting
            Panda: getMainGene setMainGene MainGene, getHiddenGene setHiddenGene HiddenGene
            Parrot: getVariant setVariant Variant#
            Phantom: getSize setSize size, getAnchorLocation setAnchorLocation anchor_pos
            PufferFish: getPuffState setPuffState PuffState
            Rabbit: getMoreCarrotTicks setMoreCarrotTicks MoreCarrotTicks
            Raider: isPatrolLeader setPatrolLeader PatrolLeader, isCanJoinRaid setCanJoinRaid CanJoinRaid, \
            getWave setWave Wave
            Ravager: getAttackTicks setAttackTicks AttackTick, getStunnedTicks setStunnedTicks StunTick, \
            getRoarTicks setRoarTicks RoarTick
            Salmon: getVariant setVariant type
            Sheep: getColor setColor Color
            Shulker: getColor setColor Color, getAttachedFace setAttachedFace AttachFace#
            Skeleton: getConversionTime setConversionTime StrayConversionTime, inPowderedSnowTime - FreezingTime
            Snowman: isDerp setDerp !Pumpkin
            SulfurCube: getFuseTicks setFuseTicks fuse
            Turtle: hasEgg setHasEgg has_egg
            Vex: getBound setBound bound_pos, getLimitedLifetimeTicks setLimitedLifetimeTicks life_ticks
            Villager: getProfession setProfession VillagerData.profession, getVillagerType setVillagerType VillagerData.type, \
            getVillagerLevel setVillagerLevel VillagerData.level=1, getVillagerExperience setVillagerExperience Xp, \
            getRestocksToday setRestocksToday RestocksToday
            ZombieVillager: getVillagerProfession setVillagerProfession VillagerData.profession, \
            getVillagerType setVillagerType VillagerData.type, getConversionTime setConversionTime ConversionTime
            Vindicator: isJohnny setJohnny Johnny
            WanderingTrader: getDespawnDelay setDespawnDelay DespawnDelay, \
            getWanderingTowards setWanderingTowards wander_target
            Wither: getInvulnerabilityTicks setInvulnerabilityTicks Invul, getInvulnerableTicks setInvulnerableTicks Invul
            Zombie: canBreakDoors setCanBreakDoors CanBreakDoors, getConversionTime setConversionTime DrownedConversionTime
            """;

    static void register() {
        for (String line : TABLE.lines().toList()) {
            int colon = line.indexOf(':');
            Class<?> of = EntityMethods.type(line.substring(0, colon));
            for (String field : line.substring(colon + 1).split(",")) {
                String[] words = field.trim().split(" ");
                Field saved = Field.parse(words[2]);
                if (!words[0].equals("-")) {
                    Type type = EntityMethods.method(of, words[0], 0).getGenericReturnType();
                    EntityMethods.on(of, words[0], 0, (entity, args) -> saved.read(entity, type));
                }
                if (!words[1].equals("-")) {
                    Type type = EntityMethods.method(of, words[1], 1).getGenericParameterTypes()[0];
                    EntityMethods.on(of, words[1], 1, (entity, args) -> {
                        saved.write(entity, type, args[0]);
                        return null;
                    });
                }
            }
        }
    }

    private record Field(String path, boolean opposite, boolean counted, Double otherwise) {

        static Field parse(String text) {
            boolean opposite = text.startsWith("!");
            String path = opposite ? text.substring(1) : text;
            Double otherwise = null;
            int equals = path.indexOf('=');
            if (equals >= 0) {
                otherwise = Double.valueOf(path.substring(equals + 1));
                path = path.substring(0, equals);
            }
            boolean counted = path.endsWith("#");
            return new Field(counted ? path.substring(0, path.length() - 1) : path, opposite, counted, otherwise);
        }

        Object read(FerriteEntity entity, Type type) {
            Object tree = entity.get(path);
            if (tree == null) {
                tree = otherwise;
            }
            if (opposite) {
                return !FerriteItemTree.flag(tree, false);
            }
            if (counted) {
                Object[] constants = ((Class<?>) type).getEnumConstants();
                int index = FerriteItemTree.integer(tree, 0);
                return constants[index >= 0 && index < constants.length ? index : 0];
            }
            return value(entity, type, tree);
        }

        void write(FerriteEntity entity, Type type, Object value) {
            if (opposite) {
                entity.put(path, (byte) (Boolean.TRUE.equals(value) ? 0 : 1));
            } else if (counted) {
                entity.put(path, ((Enum<?>) value).ordinal());
            } else {
                entity.put(path, saved(type, value));
            }
        }
    }

    /** The value of an API type that {@code tree} saves. */
    static Object value(FerriteEntity entity, Type type, Object tree) {
        if (type == byte.class) {
            return (byte) FerriteItemTree.integer(tree, 0);
        }
        if (type == short.class) {
            return (short) FerriteItemTree.integer(tree, 0);
        }
        if (tree == null && !(type instanceof Class<?> plain && plain.isPrimitive())) {
            return type == org.bukkit.inventory.ItemStack.class
                    ? new org.bukkit.inventory.ItemStack(Material.AIR, 0)
                    : type == net.kyori.adventure.util.TriState.class
                            ? net.kyori.adventure.util.TriState.NOT_SET
                            : null;
        }
        if (type == BlockData.class) {
            return block(tree);
        }
        if (type == Color.class) {
            return Color.fromARGB(FerriteItemTree.integer(tree, 0));
        }
        if (type == DyeColor.class && tree instanceof Number number) {
            DyeColor[] colors = DyeColor.values();
            int index = number.intValue();
            return index >= 0 && index < colors.length ? colors[index] : null;
        }
        if (type == Location.class) {
            if (!(tree instanceof int[] at) || at.length != 3) {
                return null;
            }
            return new Location(entity.world(), at[0], at[1], at[2]);
        }
        if (type == EulerAngle.class || type == Rotations.class) {
            double[] turn = new double[3];
            List<?> degrees = FerriteItemTree.list(tree);
            for (int axis = 0; axis < 3 && axis < degrees.size(); axis++) {
                turn[axis] = ((Number) degrees.get(axis)).doubleValue();
            }
            return type == Rotations.class
                    ? Rotations.ofDegrees(turn[0], turn[1], turn[2])
                    : new EulerAngle(Math.toRadians(turn[0]), Math.toRadians(turn[1]), Math.toRadians(turn[2]));
        }
        return FerriteComponentCodec.read(type, tree);
    }

    /** The saved form of a value of an API type. */
    static Object saved(Type type, Object value) {
        return switch (value) {
            case null -> null;
            case BlockData data -> block(data);
            case Color color -> color.asARGB();
            case DyeColor color -> (byte) color.ordinal();
            case Location at -> new int[] {at.getBlockX(), at.getBlockY(), at.getBlockZ()};
            case Vector vector -> List.of(vector.getX(), vector.getY(), vector.getZ());
            case EulerAngle turn -> List.of(
                    (float) Math.toDegrees(turn.getX()),
                    (float) Math.toDegrees(turn.getY()),
                    (float) Math.toDegrees(turn.getZ()));
            case Rotations turn -> List.of((float) turn.x(), (float) turn.y(), (float) turn.z());
            case Entity entity -> FerriteItemTree.fromUuid(entity.getUniqueId());
            default -> FerriteComponentCodec.write(type, value);
        };
    }

    static BlockData block(Object tree) {
        if (tree instanceof String name) {
            Material material = Material.matchMaterial(name);
            return FerriteBlockData.of(material == null ? Material.AIR : material);
        }
        Map<String, Object> state = FerriteItemTree.map(tree);
        Object name = state.getOrDefault("id", state.get("Name"));
        Material material = name == null ? null : Material.matchMaterial(String.valueOf(name));
        if (material == null) {
            return FerriteBlockData.of(Material.AIR);
        }
        StringBuilder text = new StringBuilder("[");
        FerriteItemTree.map(state.getOrDefault("properties", state.get("Properties")))
                .forEach((key, value) -> text.append(text.length() == 1 ? "" : ",").append(key).append('=').append(value));
        return FerriteBlockData.parse(material, text.append(']').toString());
    }

    static Object block(BlockData data) {
        String text = data.getAsString();
        int open = text.indexOf('[');
        if (open < 0) {
            return text;
        }
        Map<String, Object> properties = new LinkedHashMap<>();
        for (String property : text.substring(open + 1, text.length() - 1).split(",")) {
            int equals = property.indexOf('=');
            properties.put(property.substring(0, equals), property.substring(equals + 1));
        }
        return Map.of("id", text.substring(0, open), "properties", properties);
    }

    /** The side a hanging entity looks to. */
    static BlockFace side(int number) {
        return switch (number) {
            case 0 -> BlockFace.DOWN;
            case 1 -> BlockFace.UP;
            case 2 -> BlockFace.NORTH;
            case 3 -> BlockFace.SOUTH;
            case 4 -> BlockFace.WEST;
            case 5 -> BlockFace.EAST;
            default -> BlockFace.SELF;
        };
    }

    static int side(BlockFace face) {
        return switch (face) {
            case DOWN -> 0;
            case UP -> 1;
            case NORTH -> 2;
            case SOUTH -> 3;
            case WEST -> 4;
            case EAST -> 5;
            default -> throw new IllegalArgumentException(face.name().toLowerCase(Locale.ROOT) + " is no side");
        };
    }
}
