package me.aurora.companion;

import java.util.ArrayList;
import java.util.Comparator;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.UUID;

import com.google.gson.JsonObject;

import net.minecraft.core.BlockPos;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.core.Direction;
import net.minecraft.core.NonNullList;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.network.chat.Component;
import net.minecraft.network.syncher.EntityDataAccessor;
import net.minecraft.network.syncher.EntityDataSerializers;
import net.minecraft.network.syncher.SynchedEntityData;
import net.minecraft.resources.ResourceLocation;
import net.minecraft.server.MinecraftServer;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.tags.BlockTags;
import net.minecraft.util.RandomSource;
import net.minecraft.world.Container;
import net.minecraft.world.ContainerHelper;
import net.minecraft.world.InteractionHand;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.EntityType;
import net.minecraft.world.entity.LivingEntity;
import net.minecraft.world.entity.PathfinderMob;
import net.minecraft.world.entity.ai.attributes.AttributeSupplier;
import net.minecraft.world.entity.ai.attributes.Attributes;
import net.minecraft.world.entity.item.ItemEntity;
import net.minecraft.world.entity.monster.Monster;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.BlockItem;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.crafting.CraftingRecipe;
import net.minecraft.world.item.crafting.Ingredient;
import net.minecraft.world.item.crafting.Recipe;
import net.minecraft.world.item.crafting.RecipeType;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.entity.AbstractFurnaceBlockEntity;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.phys.AABB;
import net.minecraft.world.phys.Vec3;

import software.bernie.geckolib.animatable.GeoEntity;
import software.bernie.geckolib.animatable.instance.AnimatableInstanceCache;
import software.bernie.geckolib.animation.AnimatableManager;
import software.bernie.geckolib.animation.AnimationController;
import software.bernie.geckolib.animation.AnimationState;
import software.bernie.geckolib.animation.RawAnimation;
import software.bernie.geckolib.animation.PlayState;
import software.bernie.geckolib.util.GeckoLibUtil;

/**
 * 小七的实体本体：一个独立存在、可自行移动与干活的伙伴（银铃 · GLM 狐娘模型）。
 *
 * <p>单人世界由服务端生成并驱动（{@link CompanionServer}）：寻路跟随、自行探索、
 * 挖掘方块 / 拾取掉落物并把战利品交给玩家；玩家保持完全自主，不再由模组代替操作。
 * 多人服务器（服务端没有本模组）时退化为客户端本地幽灵实体，只会跟随 / 待命 / 探索。</p>
 */
public class XiaoqiEntity extends PathfinderMob implements GeoEntity {
    /** 行为模式：跟随 / 待命 / 探索 / 收集 / 拾取 / 战斗。 */
    public enum Mode {
        FOLLOW("跟随"),
        STOP("待命"),
        EXPLORE("探索"),
        COLLECT("收集"),
        PICKUP("拾取"),
        FIGHT("战斗");

        public final String label;

        Mode(String label) {
            this.label = label;
        }

        public static Mode byOrdinal(int ordinal) {
            Mode[] values = values();
            return ordinal >= 0 && ordinal < values.length ? values[ordinal] : FOLLOW;
        }
    }

    /** 动作通道：0 = 无，1 = 挖矿，2 = 敲打（砍/锤），3 = 浇水，4 = 攻击。 */
    public static final int WORK_NONE = 0;
    public static final int WORK_MINE = 1;
    public static final int WORK_HAMMER = 2;
    public static final int WORK_WATER = 3;
    public static final int WORK_ATTACK = 4;

    private static final Component DISPLAY_NAME = Component.literal("§d小七");
    private static final EntityDataAccessor<Integer> DATA_MODE =
            SynchedEntityData.defineId(XiaoqiEntity.class, EntityDataSerializers.INT);
    private static final EntityDataAccessor<Integer> DATA_WORK =
            SynchedEntityData.defineId(XiaoqiEntity.class, EntityDataSerializers.INT);
    private static final EntityDataAccessor<Boolean> DATA_MOVING =
            SynchedEntityData.defineId(XiaoqiEntity.class, EntityDataSerializers.BOOLEAN);
    private static final EntityDataAccessor<Boolean> DATA_RUNNING =
            SynchedEntityData.defineId(XiaoqiEntity.class, EntityDataSerializers.BOOLEAN);

    private static final int CARRIED_SLOTS = 27;
    private static final int PLAYER_INVENTORY_SLOTS = 36;
    private static final int TASK_TIMEOUT_TICKS = 20 * 90;

    private final AnimatableInstanceCache geoCache = GeckoLibUtil.createInstanceCache(this);
    /** 小七随身带着、准备交给玩家的战利品。 */
    private final NonNullList<ItemStack> carried = NonNullList.withSize(CARRIED_SLOTS, ItemStack.EMPTY);
    private final Map<Long, Long> failedBlocks = new HashMap<>();

    private UUID ownerUUID;
    /** 多人服务器回退：只在客户端存在的幽灵实体标记。 */
    private boolean ghost;

    /* ── 客户端幽灵回退字段 ─────────────────────────────── */
    private Vec3 anchor = Vec3.ZERO;
    private boolean lookingAtPlayer = false;
    private int animTicks = 0;

    /* ── 服务端 AI 状态 ─────────────────────────────────── */
    private int workTicks = 0;
    private int lookAtOwnerTicks = 0;
    private int taskTicks = 0;
    private int attackCooldown = 0;

    private String collectKind = "";
    private int collectWanted = 0;
    private int collectDone = 0;
    private boolean collectFinishing = false;
    private BlockPos targetBlock = null;
    private int miningTicks = 0;
    private int miningNeeded = 0;
    private int blockAttemptTicks = 0;
    private int blockFailures = 0;
    private int dropWaitTicks = 0;
    private ItemEntity targetItem = null;
    private int pickupIdleTicks = 0;
    private LivingEntity fightTarget = null;
    private int noTargetTicks = 0;
    private Vec3 wanderTarget = null;
    private int wanderTimer = 0;
    private int wanderCooldown = 0;
    private int wanderRadius = 10;

    /* ── v1.0.3 新增任务：放置 / 定点移动 / 箱子 / 熔炉 / 点名打怪 ── */
    private static final int WALK_STUCK = -1;
    private static final int WALK_WALKING = 0;
    private static final int WALK_ARRIVED = 1;

    private static final int CHEST_NONE = 0;
    private static final int CHEST_PUT = 1;
    private static final int CHEST_TAKE = 2;
    private static final int CHEST_VIEW = 3;

    private int stallTicks = 0;

    private String placeKind = "";
    private int placeLeft = 0;
    private int placePlaced = 0;
    private int placeTimer = 0;
    private BlockPos gotoTarget = null;
    private boolean gotoTeleported = false;
    private int chestGoal = CHEST_NONE;
    private String chestItem = "";
    private int chestAmount = 0;
    private BlockPos chestPos = null;
    private String smeltKind = "";
    private int smeltAmount = 0;
    private BlockPos smeltPos = null;
    /** 玩家点名要打的生物类型；空 = 任何敌对生物。 */
    private String fightKind = "";
    /** 拾取任务的额度：捡够 pickupWanted 件就收手（0 = 不限）。 */
    private int pickupWanted = 0;
    private int pickupDone = 0;

    private Vec3 navTarget = null;
    private double lastX;
    private double lastY;
    private double lastZ;
    private boolean hasLastPos = false;
    private int moveCheckTicks = 0;
    private int stuckTicks = 0;
    private double stuckX;
    private double stuckZ;

    public XiaoqiEntity(EntityType<? extends XiaoqiEntity> type, Level level) {
        super(type, level);
        setSilent(true);
        setInvulnerable(true);
        setPersistenceRequired();
        setCustomName(DISPLAY_NAME);
        setCustomNameVisible(true);
    }

    public static AttributeSupplier.Builder createAttributes() {
        return MobAttributes.create();
    }

    /** 单例工具，避免与 Mob.createMobAttributes 的静态导入混淆。 */
    private static final class MobAttributes {
        private static AttributeSupplier.Builder create() {
            return PathfinderMob.createMobAttributes()
                    .add(Attributes.MAX_HEALTH, 20.0D)
                    .add(Attributes.MOVEMENT_SPEED, 0.32D)
                    .add(Attributes.FOLLOW_RANGE, 32.0D);
        }
    }

    /* ── 同步数据 / 展示名 ──────────────────────────────── */

    @Override
    protected void defineSynchedData(SynchedEntityData.Builder builder) {
        super.defineSynchedData(builder);
        builder.define(DATA_MODE, Mode.FOLLOW.ordinal());
        builder.define(DATA_WORK, WORK_NONE);
        builder.define(DATA_MOVING, false);
        builder.define(DATA_RUNNING, false);
    }

    @Override
    public Component getCustomName() {
        return DISPLAY_NAME;
    }

    @Override
    public boolean hasCustomName() {
        return true;
    }

    @Override
    public boolean isCustomNameVisible() {
        return true;
    }

    public Mode mode() {
        return Mode.byOrdinal(getEntityData().get(DATA_MODE));
    }

    public void setMode(Mode mode) {
        getEntityData().set(DATA_MODE, mode.ordinal());
    }

    public int getWork() {
        return getEntityData().get(DATA_WORK);
    }

    public boolean isMoving() {
        return getEntityData().get(DATA_MOVING);
    }

    public boolean isRunning() {
        return getEntityData().get(DATA_RUNNING);
    }

    /** 设置当前表演动作（时长由调用方给的 tick 数决定）。 */
    public void setWork(int work, int ticks) {
        if (work == WORK_NONE) {
            clearWork();
            return;
        }
        if (getEntityData().get(DATA_WORK) != work) {
            getEntityData().set(DATA_WORK, work);
        }
        workTicks = Math.max(workTicks, Math.max(1, ticks));
    }

    public void clearWork() {
        workTicks = 0;
        if (getEntityData().get(DATA_WORK) != WORK_NONE) {
            getEntityData().set(DATA_WORK, WORK_NONE);
        }
    }

    public UUID getOwnerUUID() {
        return ownerUUID;
    }

    public void setOwnerUUID(UUID ownerUUID) {
        this.ownerUUID = ownerUUID;
    }

    public boolean isOwnedBy(Entity entity) {
        return ownerUUID != null && entity != null && ownerUUID.equals(entity.getUUID());
    }

    @Override
    public boolean removeWhenFarAway(double distanceToClosestPlayer) {
        return false;
    }

    @Override
    public boolean isPushable() {
        return false;
    }

    @Override
    public boolean canBeCollidedWith() {
        return false;
    }

    @Override
    protected void registerGoals() {
        // 所有行为都由 customServerAiStep 里的状态机驱动；不注册原版 AI 目标。
    }

    @Override
    public void aiStep() {
        if (ghost) {
            return;
        }
        super.aiStep();
    }

    @Override
    public void tick() {
        super.tick();
    }

    @Override
    public double getTick(Object entity) {
        return ghost ? animTicks : tickCount;
    }

    /* ── 存档 ─────────────────────────────────────────────── */

    @Override
    public void addAdditionalSaveData(CompoundTag tag) {
        super.addAdditionalSaveData(tag);
        if (ownerUUID != null) {
            tag.putUUID("Owner", ownerUUID);
        }
        tag.putInt("Mode", mode().ordinal());
        ContainerHelper.saveAllItems(tag, carried, level().registryAccess());
    }

    @Override
    public void readAdditionalSaveData(CompoundTag tag) {
        super.readAdditionalSaveData(tag);
        if (tag.hasUUID("Owner")) {
            ownerUUID = tag.getUUID("Owner");
        }
        if (tag.contains("Mode")) {
            setMode(Mode.byOrdinal(tag.getInt("Mode")));
        }
        if (level() != null) {
            ContainerHelper.loadAllItems(tag, carried, level().registryAccess());
        }
    }

    /* ── 多人服务器回退：客户端幽灵 ─────────────────────── */

    public void markGhost() {
        ghost = true;
        setNoGravity(true);
        setInvulnerable(true);
        setSilent(true);
        setPersistenceRequired();
    }

    public boolean isGhost() {
        return ghost;
    }

    public void setAnchor(Vec3 anchor) {
        this.anchor = anchor;
    }

    public void setLookingAtPlayer(boolean lookingAtPlayer) {
        this.lookingAtPlayer = lookingAtPlayer;
    }

    /** 仅幽灵实体使用：由客户端每 tick 推进位置与动画时钟。 */
    public void clientTick() {
        if (!ghost || !level().isClientSide) {
            return;
        }
        animTicks++;
        if (workTicks > 0 && --workTicks == 0 && getEntityData().get(DATA_WORK) != WORK_NONE) {
            getEntityData().set(DATA_WORK, WORK_NONE);
        }
        Vec3 delta = anchor.subtract(position());
        double distance = delta.length();
        boolean moving = distance > 0.06D;
        if (distance > 0.0001D) {
            Vec3 step = distance > 0.45D ? delta.normalize().scale(0.45D) : delta;
            setPos(getX() + step.x, getY() + step.y, getZ() + step.z);
        }
        if (getEntityData().get(DATA_MOVING) != moving) {
            getEntityData().set(DATA_MOVING, moving);
        }
        if (lookingAtPlayer) {
            var player = level().getNearestPlayer(this, 64.0D);
            if (player != null) {
                faceToward(player.getEyePosition());
            }
        } else {
            yBodyRot = getYRot();
            yHeadRot = getYRot();
        }
    }

    private void faceToward(Vec3 target) {
        Vec3 look = target.subtract(position().add(0, 1.6, 0));
        double horizontal = Math.sqrt(look.x * look.x + look.z * look.z);
        float yaw = (float) (Math.atan2(look.z, look.x) * 180.0 / Math.PI) - 90.0F;
        setYRot(yaw);
        setXRot((float) (-Math.atan2(look.y, horizontal) * 180.0 / Math.PI));
        yBodyRot = yaw;
        yHeadRot = yaw;
    }

    /* ── 服务端 AI：每 tick 状态机 ──────────────────────── */

    @Override
    protected void customServerAiStep() {
        super.customServerAiStep();
        if (level().isClientSide) {
            return;
        }
        if (workTicks > 0) {
            workTicks--;
            if (workTicks == 0 && getEntityData().get(DATA_WORK) != WORK_NONE) {
                getEntityData().set(DATA_WORK, WORK_NONE);
            }
        }
        if (attackCooldown > 0) {
            attackCooldown--;
        }
        if (tickCount % 40 == 0) {
            // 客户端上报给启动器的「伙伴现状」快照（服务端线程生成，客户端只读字符串）。
            CompanionResults.publishState(describeSelf());
        }
        if (lookAtOwnerTicks > 0) {
            lookAtOwnerTicks--;
        }
        ServerPlayer owner = ownerPlayer();
        if (owner != null && owner.level() != level()) {
            CompanionServer.relocateForOwner(owner, this);
            return;
        }
        if (owner == null) {
            stopNavigation();
            clearWork();
            updateMovementState();
            return;
        }
        Mode mode = mode();
        if (mode != Mode.STOP) {
            switch (mode) {
                case FOLLOW -> {
                    if (!tickPendingTask(owner)) {
                        tickFollow(owner);
                    }
                }
                case EXPLORE -> tickExplore(owner);
                case COLLECT -> tickCollect(owner);
                case PICKUP -> tickPickup(owner);
                case FIGHT -> tickFight(owner);
                default -> {
                }
            }
            if (mode != Mode.STOP) {
                deliverIfNear(owner);
            }
        } else {
            stopNavigation();
        }
        if (lookAtOwnerTicks > 0) {
            getLookControl().setLookAt(owner, 30.0F, 30.0F);
        }
        updateMovementState();
        updateStuck();
    }

    private ServerPlayer ownerPlayer() {
        if (level().isClientSide || ownerUUID == null) {
            return null;
        }
        MinecraftServer server = level().getServer();
        return server == null ? null : server.getPlayerList().getPlayer(ownerUUID);
    }

    /* ── 跟随 / 拾取 / 交付 ─────────────────────────────── */

    private void tickFollow(ServerPlayer owner) {
        double distOwner = distanceTo(owner);
        if (distOwner > 16.0D) {
            teleportNearOwner(owner);
            return;
        }
        // 顺手捡起附近的掉落物，再交回给玩家。
        if (targetItem == null || targetItem.isRemoved() || targetItem.getItem().isEmpty()) {
            targetItem = findNearestItem(6.0D, false);
        }
        if (targetItem != null) {
            tickGoPickup(targetItem, 1.05D);
            return;
        }
        Vec3 followPos = followPoint(owner);
        double distance = position().distanceTo(followPos);
        if (distance > 2.8D) {
            navigateTo(followPos, distOwner > 8.0D ? 1.25D : 1.0D);
        } else {
            stopNavigation();
            if (distOwner < 6.0D && tickCount % 40 == 0) {
                getLookControl().setLookAt(owner, 10.0F, 10.0F);
            }
        }
    }

    private Vec3 followPoint(ServerPlayer owner) {
        double yaw = Math.toRadians(owner.getYRot());
        Vec3 back = new Vec3(-Math.sin(yaw), 0.0D, Math.cos(yaw)).scale(-2.1D);
        Vec3 side = new Vec3(Math.cos(yaw), 0.0D, Math.sin(yaw)).scale(0.9D);
        return owner.position().add(back).add(side);
    }

    private void tickGoPickup(ItemEntity item, double speed) {
        if (item.isRemoved() || item.getItem().isEmpty()) {
            targetItem = null;
            return;
        }
        Vec3 pos = item.position();
        double distSqr = position().distanceToSqr(pos);
        if (distSqr <= 2.0D * 2.0D) {
            stopNavigation();
            if (item.hasPickUpDelay()) {
                return;
            }
            if (pickupItemEntity(item)) {
                targetItem = null;
            }
            return;
        }
        if (distSqr > 24.0D * 24.0D) {
            targetItem = null;
            return;
        }
        navigateTo(new Vec3(pos.x, pos.y, pos.z), speed);
    }

    private ItemEntity findNearestItem(double radius, boolean includeDelay) {
        AABB box = getBoundingBox().inflate(radius, 4.0D, radius);
        List<ItemEntity> items = level().getEntitiesOfClass(ItemEntity.class, box,
                item -> item.isAlive() && !item.getItem().isEmpty() && (includeDelay || !item.hasPickUpDelay()));
        ItemEntity best = null;
        double bestDist = Double.MAX_VALUE;
        for (ItemEntity item : items) {
            double dist = item.distanceToSqr(this);
            if (dist <= radius * radius && dist < bestDist) {
                bestDist = dist;
                best = item;
            }
        }
        return best;
    }

    private boolean pickupItemEntity(ItemEntity item) {
        if (item.isRemoved() || item.getItem().isEmpty() || item.hasPickUpDelay()) {
            return false;
        }
        ItemStack stack = item.getItem().copy();
        int before = stack.getCount();
        ItemStack remainder = addToCarried(stack);
        int moved = before - remainder.getCount();
        if (moved <= 0) {
            return false;
        }
        if (remainder.isEmpty()) {
            item.discard();
        } else {
            item.setItem(remainder);
        }
        return true;
    }

    private ItemStack addToCarried(ItemStack stack) {
        ItemStack remaining = stack.copy();
        for (int i = 0; i < carried.size() && !remaining.isEmpty(); i++) {
            ItemStack slot = carried.get(i);
            if (slot.isEmpty()) {
                carried.set(i, remaining.copy());
                remaining = ItemStack.EMPTY;
            } else if (ItemStack.isSameItemSameComponents(slot, remaining)) {
                int can = Math.min(remaining.getCount(), slot.getMaxStackSize() - slot.getCount());
                if (can > 0) {
                    slot.grow(can);
                    remaining.shrink(can);
                }
            }
        }
        return remaining;
    }

    private int carriedCount() {
        int total = 0;
        for (ItemStack stack : carried) {
            if (!stack.isEmpty()) {
                total += stack.getCount();
            }
        }
        return total;
    }

    private void deliverIfNear(ServerPlayer owner) {
        if (carriedCount() > 0 && distanceTo(owner) <= 3.2D) {
            deliverCarried(owner);
        }
    }

    /** 把随身物品放进玩家背包（放不下的掉在玩家脚下）；退出世界时也会调用。 */
    public void deliverCarried(ServerPlayer owner) {
        StringBuilder summary = new StringBuilder();
        int total = 0;
        int kinds = 0;
        for (int i = 0; i < carried.size(); i++) {
            ItemStack stack = carried.get(i);
            if (stack.isEmpty()) {
                continue;
            }
            int amount = stack.getCount();
            String name = stack.getHoverName().getString();
            ItemStack leftover = giveToPlayer(owner, stack);
            int given = amount - leftover.getCount();
            if (!leftover.isEmpty()) {
                ItemEntity drop = new ItemEntity(level(), owner.getX(), owner.getY() + 0.4D, owner.getZ(), leftover);
                drop.setDefaultPickUpDelay();
                level().addFreshEntity(drop);
            }
            if (given > 0) {
                total += given;
                if (kinds < 3) {
                    if (kinds > 0) {
                        summary.append("、");
                    }
                    summary.append(name).append("×").append(given);
                    kinds++;
                }
            }
            carried.set(i, ItemStack.EMPTY);
        }
        if (total > 0) {
            owner.inventoryMenu.broadcastChanges();
            owner.containerMenu.broadcastChanges();
            if (kinds >= 3) {
                summary.append(" 等");
            }
            notifyOwner(owner, "把收集到的物品交给你了：" + summary + "（共 " + total + " 件）。");
        }
    }

    private ItemStack giveToPlayer(ServerPlayer player, ItemStack stack) {
        ItemStack remaining = stack.copy();
        var inventory = player.getInventory();
        for (int i = 0; i < PLAYER_INVENTORY_SLOTS && !remaining.isEmpty(); i++) {
            ItemStack slot = inventory.getItem(i);
            if (!slot.isEmpty() && ItemStack.isSameItemSameComponents(slot, remaining)
                    && slot.getCount() < slot.getMaxStackSize()) {
                int can = Math.min(remaining.getCount(), slot.getMaxStackSize() - slot.getCount());
                slot.grow(can);
                remaining.shrink(can);
            }
        }
        for (int i = 0; i < PLAYER_INVENTORY_SLOTS && !remaining.isEmpty(); i++) {
            if (inventory.getItem(i).isEmpty()) {
                inventory.setItem(i, remaining.copy());
                remaining = ItemStack.EMPTY;
            }
        }
        return remaining;
    }

    /** 交给新生成的小七继承（跨维度迁移用）。 */
    public void copyCarriedFrom(XiaoqiEntity other) {
        for (int i = 0; i < Math.min(carried.size(), other.carried.size()); i++) {
            carried.set(i, other.carried.get(i).copy());
        }
    }

    /** 把另一只小七随身的物品合并过来。 */
    public void absorbCarriedFrom(XiaoqiEntity other) {
        for (int i = 0; i < other.carried.size(); i++) {
            ItemStack stack = other.carried.get(i);
            if (stack.isEmpty()) {
                continue;
            }
            ItemStack leftover = addToCarried(stack.copy());
            other.carried.set(i, leftover);
        }
    }

    /* ── 收集方块 ─────────────────────────────────────────── */

    private void tickCollect(ServerPlayer owner) {
        taskTicks++;
        if (taskTicks > TASK_TIMEOUT_TICKS) {
            finishCollect(owner, "这件事花的时间有点久，我先停下了。");
            return;
        }
        // 刚挖下来的掉落物等落地/过拾取延迟，捡完再继续。
        if (dropWaitTicks > 0) {
            dropWaitTicks--;
            ItemEntity drop = findNearestItem(6.0D, false);
            if (drop != null) {
                tickGoPickup(drop, 1.1D);
            }
            if (dropWaitTicks == 0 && collectFinishing) {
                finishCollect(owner, "收集好了，一共 " + collectDone + " 份" + collectLabel(collectKind) + "。");
            }
            return;
        }
        if (targetItem != null && !targetItem.isRemoved() && !targetItem.getItem().isEmpty()) {
            tickGoPickup(targetItem, 1.1D);
            return;
        }
        if (targetBlock == null) {
            BlockPos found = findNearestBlock(collectKind, 14);
            if (found == null) {
                if (collectDone > 0) {
                    finishCollect(owner, "收集好了，一共 " + collectDone + " 份" + collectLabel(collectKind) + "。");
                } else {
                    finishCollect(owner, "附近没找到可以收集的" + collectLabel(collectKind) + "。");
                }
                return;
            }
            targetBlock = found;
            miningTicks = 0;
            miningNeeded = 0;
            blockAttemptTicks = 0;
            stopNavigation();
        }
        BlockState state = level().getBlockState(targetBlock);
        if (state.isAir() || !matchesBlock(state, collectKind)) {
            targetBlock = null;
            miningNeeded = 0;
            miningTicks = 0;
            clearWork();
            stopNavigation();
            return;
        }
        Vec3 center = Vec3.atCenterOf(targetBlock);
        if (miningNeeded > 0) {
            if (position().distanceTo(center) > 4.6D) {
                miningNeeded = 0;
                miningTicks = 0;
                clearWork();
                return;
            }
            getLookControl().setLookAt(center);
            miningTicks++;
            int progress = Math.min(9, (int) (10.0D * miningTicks / miningNeeded));
            if (level() instanceof ServerLevel serverLevel) {
                serverLevel.destroyBlockProgress(getId(), targetBlock, progress);
            }
            setWork(WORK_MINE, Math.max(4, miningNeeded - miningTicks + 2));
            if (miningTicks >= miningNeeded) {
                breakBlock(targetBlock, state);
                if (level() instanceof ServerLevel serverLevel) {
                    serverLevel.destroyBlockProgress(getId(), targetBlock, -1);
                }
                collectDone++;
                targetBlock = null;
                miningNeeded = 0;
                miningTicks = 0;
                clearWork();
                stopNavigation();
                dropWaitTicks = 24;
                if (collectDone >= collectWanted) {
                    collectFinishing = true;
                }
            }
            return;
        }
        if (!nearHoriz(center, 3.0D) || Math.abs(getY() - targetBlock.getY()) > 3.0D) {
            blockAttemptTicks++;
            navigateTo(new Vec3(targetBlock.getX() + 0.5D, targetBlock.getY(), targetBlock.getZ() + 0.5D), 1.15D);
            if (blockAttemptTicks > 100 || (getNavigation().isDone() && blockAttemptTicks > 25)) {
                failedBlocks.put(targetBlock.asLong(), level().getGameTime() + 240L);
                targetBlock = null;
                blockFailures++;
                stopNavigation();
                if (blockFailures > 8) {
                    finishCollect(owner, "附近能走到的" + collectLabel(collectKind) + "都找过了，先停下。");
                }
            }
            return;
        }
        stopNavigation();
        getLookControl().setLookAt(center);
        float hardness = state.getDestroySpeed(level(), targetBlock);
        if (hardness < 0.0F) {
            failedBlocks.put(targetBlock.asLong(), level().getGameTime() + 240L);
            targetBlock = null;
            return;
        }
        miningNeeded = Math.max(12, Math.min(100, Math.round(hardness * 14.0F)));
        miningTicks = 0;
        blockAttemptTicks = 0;
        setWork(WORK_MINE, miningNeeded + 4);
    }

    private void finishCollect(ServerPlayer owner, String message) {
        notifyOwner(owner, message);
        collectKind = "";
        collectWanted = 0;
        collectDone = 0;
        collectFinishing = false;
        dropWaitTicks = 0;
        targetBlock = null;
        targetItem = null;
        miningNeeded = 0;
        miningTicks = 0;
        blockFailures = 0;
        failedBlocks.clear();
        stopNavigation();
        clearWork();
        if (mode() == Mode.COLLECT) {
            setMode(Mode.FOLLOW);
        }
    }

    private String normalizeKind(String kind) {
        String k = kind == null ? "" : kind.trim().toLowerCase();
        if (k.isEmpty() || k.equals("wood") || k.equals("木材")) {
            return "log";
        }
        return k;
    }

    private String collectLabel(String kind) {
        return switch (kind) {
            case "log" -> "木头";
            case "stone" -> "石头";
            case "ore" -> "矿石";
            case "coal_ore" -> "煤矿";
            case "iron_ore" -> "铁矿";
            case "diamond_ore" -> "钻石矿";
            case "dirt" -> "泥土";
            case "sand" -> "沙子";
            default -> kind;
        };
    }

    private boolean matchesBlock(BlockState state, String kind) {
        return switch (kind) {
            case "log" -> state.is(BlockTags.LOGS);
            case "stone" -> state.is(BlockTags.BASE_STONE_OVERWORLD)
                    || state.is(Blocks.COBBLESTONE) || state.is(Blocks.COBBLED_DEEPSLATE)
                    || state.is(Blocks.STONE) || state.is(Blocks.DEEPSLATE);
            case "ore" -> state.is(BlockTags.COAL_ORES) || state.is(BlockTags.IRON_ORES)
                    || state.is(BlockTags.DIAMOND_ORES) || state.is(BlockTags.GOLD_ORES)
                    || state.is(BlockTags.REDSTONE_ORES) || state.is(BlockTags.LAPIS_ORES)
                    || state.is(BlockTags.COPPER_ORES) || state.is(BlockTags.EMERALD_ORES);
            case "coal_ore" -> state.is(BlockTags.COAL_ORES);
            case "iron_ore" -> state.is(BlockTags.IRON_ORES);
            case "diamond_ore" -> state.is(BlockTags.DIAMOND_ORES);
            case "dirt" -> state.is(BlockTags.DIRT);
            case "sand" -> state.is(BlockTags.SAND);
            default -> {
                ResourceLocation id = BuiltInRegistries.BLOCK.getKey(state.getBlock());
                yield id != null && id.getPath().contains(kind);
            }
        };
    }

    private BlockPos findNearestBlock(String kind, int radius) {
        BlockPos origin = blockPosition();
        BlockPos best = null;
        double bestDist = Double.MAX_VALUE;
        long now = level().getGameTime();
        for (int dx = -radius; dx <= radius; dx++) {
            for (int dy = -5; dy <= 6; dy++) {
                for (int dz = -radius; dz <= radius; dz++) {
                    BlockPos pos = origin.offset(dx, dy, dz);
                    Long failedUntil = failedBlocks.get(pos.asLong());
                    if (failedUntil != null && failedUntil > now) {
                        continue;
                    }
                    BlockState state = level().getBlockState(pos);
                    if (state.isAir() || !matchesBlock(state, kind)) {
                        continue;
                    }
                    if (state.getDestroySpeed(level(), pos) < 0.0F) {
                        continue;
                    }
                    double dist = distanceToSqr(pos.getX() + 0.5D, pos.getY() + 0.5D, pos.getZ() + 0.5D);
                    if (dist < bestDist) {
                        bestDist = dist;
                        best = pos;
                    }
                }
            }
        }
        return best == null ? null : best.immutable();
    }

    private void breakBlock(BlockPos pos, BlockState state) {
        if (!(level() instanceof ServerLevel serverLevel)) {
            return;
        }
        ItemStack tool = toolFor(state);
        List<ItemStack> drops = Block.getDrops(state, serverLevel, pos, serverLevel.getBlockEntity(pos), this, tool);
        serverLevel.destroyBlock(pos, false);
        for (ItemStack drop : drops) {
            if (drop.isEmpty()) {
                continue;
            }
            ItemEntity entity = new ItemEntity(serverLevel, pos.getX() + 0.5D, pos.getY() + 0.5D, pos.getZ() + 0.5D, drop.copy());
            entity.setDefaultPickUpDelay();
            serverLevel.addFreshEntity(entity);
        }
        serverLevel.levelEvent(null, 2001, pos, Block.getId(state));
    }

    private ItemStack toolFor(BlockState state) {
        if (state.is(BlockTags.LOGS)) {
            return new ItemStack(Items.DIAMOND_AXE);
        }
        if (state.is(BlockTags.DIRT) || state.is(BlockTags.SAND)) {
            return new ItemStack(Items.DIAMOND_SHOVEL);
        }
        return new ItemStack(Items.DIAMOND_PICKAXE);
    }

    /* ── 拾取附近掉落物 ─────────────────────────────────── */

    private void tickPickup(ServerPlayer owner) {
        taskTicks++;
        if (taskTicks > TASK_TIMEOUT_TICKS) {
            finishPickup(owner);
            return;
        }
        if (distanceTo(owner) > 22.0D) {
            teleportNearOwner(owner);
        }
        if (targetItem == null || targetItem.isRemoved() || targetItem.getItem().isEmpty()) {
            targetItem = findNearestItem(16.0D, false);
        }
        if (targetItem == null) {
            stopNavigation();
            pickupIdleTicks++;
            if (pickupIdleTicks > 30) {
                finishPickup(owner);
            }
            return;
        }
        pickupIdleTicks = 0;
        ItemEntity before = targetItem;
        tickGoPickup(targetItem, 1.2D);
        if (targetItem == null && before.isRemoved()) {
            pickupDone += before.getItem().getCount();
            if (pickupWanted > 0 && pickupDone >= pickupWanted) {
                finishPickup(owner);
            }
        }
    }

    private void finishPickup(ServerPlayer owner) {
        if (pickupWanted > 0) {
            notifyOwner(owner, "捡好了，一共 " + pickupDone + " 件掉落物。");
        } else {
            notifyOwner(owner, "附近能捡的掉落物都捡完啦。");
        }
        targetItem = null;
        pickupIdleTicks = 0;
        pickupWanted = 0;
        pickupDone = 0;
        stopNavigation();
        if (mode() == Mode.PICKUP) {
            setMode(Mode.FOLLOW);
        }
    }

    /* ── 自行探索 ─────────────────────────────────────────── */

    private void tickExplore(ServerPlayer owner) {
        double distOwner = distanceTo(owner);
        if (distOwner > Math.max(26.0D, wanderRadius + 12.0D)) {
            teleportNearOwner(owner);
            wanderTarget = null;
            return;
        }
        if (targetItem == null || targetItem.isRemoved() || targetItem.getItem().isEmpty()) {
            targetItem = findNearestItem(8.0D, false);
        }
        if (targetItem != null) {
            tickGoPickup(targetItem, 1.05D);
            return;
        }
        // 身上有东西时先拿回去交给玩家，再继续探索。
        if (carriedCount() > 0 && distOwner > 3.4D) {
            if (distOwner <= 2.6D || nearHoriz(owner.position(), 2.6D)) {
                stopNavigation();
                deliverCarried(owner);
                wanderTarget = null;
                wanderCooldown = 20;
            } else {
                navigateTo(owner.position(), 1.15D);
            }
            return;
        }
        if (wanderTarget == null) {
            if (wanderCooldown > 0) {
                wanderCooldown--;
                lookAround();
                return;
            }
            wanderTarget = pickWanderTarget(owner);
            wanderTimer = 0;
            if (wanderTarget == null) {
                wanderCooldown = 20;
                stopNavigation();
                return;
            }
        }
        if (nearHoriz(wanderTarget, 1.6D)) {
            wanderTarget = null;
            stopNavigation();
            wanderCooldown = 25 + random.nextInt(35);
            lookAround();
            return;
        }
        wanderTimer++;
        navigateTo(wanderTarget, 0.95D);
        if (wanderTimer > 240 || (getNavigation().isDone() && wanderTimer > 30)) {
            wanderTarget = null;
            stopNavigation();
            wanderCooldown = 10;
        }
    }

    private Vec3 pickWanderTarget(ServerPlayer owner) {
        RandomSource random = getRandom();
        Vec3 base = owner.position();
        for (int attempt = 0; attempt < 8; attempt++) {
            double angle = random.nextDouble() * Math.PI * 2.0D;
            double radius = 4.0D + random.nextDouble() * Math.max(6.0D, Math.min(40.0D, wanderRadius));
            int bx = (int) Math.floor(base.x + Math.cos(angle) * radius);
            int bz = (int) Math.floor(base.z + Math.sin(angle) * radius);
            int by = findGroundY(bx, bz, (int) Math.floor(base.y));
            if (by != Integer.MIN_VALUE) {
                return new Vec3(bx + 0.5D, by, bz + 0.5D);
            }
        }
        return null;
    }

    private int findGroundY(int x, int z, int aroundY) {
        for (int dy = 3; dy >= -5; dy--) {
            int y = aroundY + dy;
            BlockPos pos = new BlockPos(x, y, z);
            BlockState below = level().getBlockState(pos.below());
            BlockState at = level().getBlockState(pos);
            BlockState above = level().getBlockState(pos.above());
            if (!at.getFluidState().isEmpty() || !above.getFluidState().isEmpty()) {
                continue;
            }
            if (!at.getCollisionShape(level(), pos).isEmpty() || !above.getCollisionShape(level(), pos.above()).isEmpty()) {
                continue;
            }
            if (below.isAir() || !below.getFluidState().isEmpty() || below.getCollisionShape(level(), pos.below()).isEmpty()) {
                continue;
            }
            return y;
        }
        return Integer.MIN_VALUE;
    }

    private void lookAround() {
        if (getLookControl().isLookingAtTarget()) {
            return;
        }
        RandomSource random = getRandom();
        double angle = random.nextDouble() * Math.PI * 2.0D;
        getLookControl().setLookAt(getX() + Math.cos(angle) * 4.0D, getEyeY(), getZ() + Math.sin(angle) * 4.0D, 20.0F, 20.0F);
    }

    /* ── 打怪 ─────────────────────────────────────────────── */

    private void tickFight(ServerPlayer owner) {
        taskTicks++;
        if (taskTicks > TASK_TIMEOUT_TICKS) {
            finishFight(owner);
            return;
        }
        if (fightTarget == null || !fightTarget.isAlive() || fightTarget.level() != level()
                || fightTarget.distanceTo(owner) > 26.0D) {
            fightTarget = findNearestHostile(owner.position(), 14.0D);
            if (fightTarget == null) {
                noTargetTicks++;
                if (noTargetTicks > 30) {
                    finishFight(owner);
                } else {
                    stopNavigation();
                    lookAround();
                }
                return;
            }
            noTargetTicks = 0;
        }
        double dist = distanceTo(fightTarget);
        if (dist > 2.5D) {
            navigateTo(fightTarget.position(), 1.35D);
            getLookControl().setLookAt(fightTarget, 30.0F, 30.0F);
            return;
        }
        stopNavigation();
        getLookControl().setLookAt(fightTarget, 30.0F, 30.0F);
        setWork(WORK_ATTACK, 8);
        if (attackCooldown <= 0) {
            attackCooldown = 18;
            if (fightTarget.hurt(level().damageSources().mobAttack(this), 4.0F)) {
                swing(InteractionHand.MAIN_HAND);
            }
        }
    }

    private LivingEntity findNearestHostile(Vec3 center, double radius) {
        AABB box = new AABB(center.x - radius, center.y - 6.0D, center.z - radius,
                center.x + radius, center.y + 6.0D, center.z + radius);
        List<LivingEntity> found = level().getEntitiesOfClass(LivingEntity.class, box,
                entity -> entity != this && entity.isAlive()
                        && (fightKind.isEmpty() ? entity instanceof Monster : matchesEntityKind(entity, fightKind)));
        return found.stream()
                .min(Comparator.comparingDouble(this::distanceToSqr))
                .orElse(null);
    }

    private static boolean matchesEntityKind(Entity entity, String kind) {
        ResourceLocation id = BuiltInRegistries.ENTITY_TYPE.getKey(entity.getType());
        return id != null && (id.getPath().equals(kind) || id.getPath().contains(kind));
    }

    private void finishFight(ServerPlayer owner) {
        notifyOwner(owner, "附近没有怪物啦。");
        fightTarget = null;
        noTargetTicks = 0;
        stopNavigation();
        clearWork();
        if (mode() == Mode.FIGHT) {
            setMode(Mode.FOLLOW);
        }
    }

    /* ── 指令入口 ─────────────────────────────────────────── */

    /** 旧版启动器（没有结构化参数）走这条路径。 */
    public void handleServerAction(ServerPlayer owner, String action, String target, int count) {
        handleServerAction(owner, action, target, count, null);
    }

    /**
     * 指令入口。params 是模型在 ```command 代码块里写的结构化参数，target / count 是
     * 兼容旧启动器的兜底字段——参数缺失时仍然能用，新版启动器则以 params 为准。
     */
    public void handleServerAction(ServerPlayer owner, String action, String target, int count, JsonObject params) {
        if (level().isClientSide || owner == null) {
            return;
        }
        String act = action == null ? "" : action.trim().toLowerCase();
        switch (act) {
            case "follow" -> {
                resetTask();
                setMode(Mode.FOLLOW);
            }
            case "stop" -> {
                resetTask();
                setMode(Mode.STOP);
            }
            case "come" -> {
                resetTask();
                setMode(Mode.FOLLOW);
                teleportNearOwner(owner);
                deliverCarried(owner);
            }
            case "look" -> {
                int seconds = intParam(params, "seconds", count > 0 ? count : 5, 1, 60);
                lookAtOwnerTicks = Math.max(lookAtOwnerTicks, seconds * 20);
            }
            case "explore", "auto" -> {
                resetTask();
                setMode(Mode.EXPLORE);
                wanderRadius = intParam(params, "radius", count > 0 ? count : 24, 8, 48);
                wanderCooldown = 10;
            }
            case "collect" -> {
                resetTask();
                setMode(Mode.COLLECT);
                collectKind = normalizeKind(prefer(param(params, "kind"), target));
                collectWanted = intParam(params, "num", count > 0 ? count : 4, 1, 64);
                collectDone = 0;
                taskTicks = 0;
                if (distanceTo(owner) > 18.0D) {
                    teleportNearOwner(owner);
                }
            }
            case "pickup" -> {
                resetTask();
                setMode(Mode.PICKUP);
                taskTicks = 0;
                pickupIdleTicks = 0;
                pickupDone = 0;
                pickupWanted = intParam(params, "num", count > 0 ? count : 0, 0, 64);
                if (distanceTo(owner) > 18.0D) {
                    teleportNearOwner(owner);
                }
            }
            case "fight" -> {
                resetTask();
                setMode(Mode.FIGHT);
                taskTicks = 0;
                noTargetTicks = 0;
                fightKind = normalizeKind(prefer(param(params, "mob"), target));
                if (fightKind.equals("log")) {
                    fightKind = "";
                }
                if (distanceTo(owner) > 18.0D) {
                    teleportNearOwner(owner);
                }
            }
            case "craft" -> {
                resetTask();
                setMode(Mode.FOLLOW);
                craftForOwner(owner, prefer(param(params, "item"), target),
                        intParam(params, "num", count > 0 ? count : 1, 1, 16));
            }
            case "place" -> {
                startPlace(owner, prefer(param(params, "type"), target),
                        intParam(params, "num", count > 0 ? count : 1, 1, 16));
            }
            case "goto" -> startGoTo(owner, params, target);
            case "chest_put", "chest_take", "chest_view" -> {
                resetTask();
                setMode(Mode.FOLLOW);
                chestGoal = switch (act) {
                    case "chest_put" -> CHEST_PUT;
                    case "chest_take" -> CHEST_TAKE;
                    default -> CHEST_VIEW;
                };
                chestItem = normalizeKind(prefer(param(params, "item"), target));
                chestAmount = intParam(params, "num", count, 0, 512);
                taskTicks = 0;
                stallTicks = 0;
                if (distanceTo(owner) > 18.0D) {
                    teleportNearOwner(owner);
                }
            }
            case "smelt" -> {
                resetTask();
                setMode(Mode.FOLLOW);
                smeltKind = normalizeKind(prefer(param(params, "item"), target));
                if (smeltKind.isEmpty()) {
                    notifyOwner(owner, "要烧什么东西呢？说一下物品名就好。");
                } else {
                    smeltAmount = intParam(params, "num", count > 0 ? count : 1, 1, 16);
                    taskTicks = 0;
                    stallTicks = 0;
                }
            }
            case "give" -> {
                resetTask();
                setMode(Mode.FOLLOW);
                giveFromCarried(owner, normalizeKind(prefer(param(params, "item"), target)),
                        intParam(params, "num", count > 0 ? count : 0, 0, 512));
            }
            case "discard" -> discardCarried(owner, normalizeKind(prefer(param(params, "item"), target)),
                    intParam(params, "num", count > 0 ? count : 512, 1, 512));
            case "say" -> speak(owner, prefer(param(params, "message"), target));
            default -> {
            }
        }
    }

    /* ── 参数读取 ─────────────────────────────────────────── */

    private static String prefer(String first, String fallback) {
        return first == null || first.isBlank() ? (fallback == null ? "" : fallback.trim()) : first.trim();
    }

    private static String param(JsonObject params, String key) {
        if (params == null || !params.has(key) || params.get(key).isJsonNull()) {
            return "";
        }
        try {
            return params.get(key).getAsString().trim();
        } catch (RuntimeException e) {
            return "";
        }
    }

    private static int intParam(JsonObject params, String key, int fallback, int min, int max) {
        int value = fallback;
        if (params != null && params.has(key) && !params.get(key).isJsonNull()) {
            try {
                value = (int) Math.floor(Double.parseDouble(params.get(key).getAsString().trim()));
            } catch (RuntimeException e) {
                value = fallback;
            }
        }
        return Math.max(min, Math.min(max, value));
    }

    private static double numParam(JsonObject params, String key, double fallback) {
        if (params == null || !params.has(key) || params.get(key).isJsonNull()) {
            return fallback;
        }
        try {
            return Double.parseDouble(params.get(key).getAsString().trim());
        } catch (RuntimeException e) {
            return fallback;
        }
    }

    /** 兜底解析旧版 "120, 71, -44" 形式的坐标串。 */
    private static double[] parseCoords(String raw) {
        if (raw == null || raw.isBlank()) {
            return null;
        }
        String[] parts = raw.trim().split("[,\\s]+");
        if (parts.length < 3) {
            return null;
        }
        try {
            return new double[]{Double.parseDouble(parts[0]), Double.parseDouble(parts[1]), Double.parseDouble(parts[2])};
        } catch (RuntimeException e) {
            return null;
        }
    }

    private static String describeBlockPos(BlockPos pos) {
        return "(" + pos.getX() + ", " + pos.getY() + ", " + pos.getZ() + ")";
    }

    private static boolean matchesItemKind(ItemStack stack, String kind) {
        if (kind == null || kind.isEmpty()) {
            return true;
        }
        ResourceLocation id = BuiltInRegistries.ITEM.getKey(stack.getItem());
        return id != null && (id.getPath().equals(kind) || id.getPath().contains(kind));
    }

    /** 从随身栏里按名字取出最多 max 件（max<=0 = 全部）。 */
    private List<ItemStack> takeFromCarried(String kind, int max) {
        List<ItemStack> taken = new ArrayList<>();
        int want = max;
        for (int i = 0; i < carried.size(); i++) {
            ItemStack slot = carried.get(i);
            if (slot.isEmpty() || !matchesItemKind(slot, kind)) {
                continue;
            }
            int take = want > 0 ? Math.min(want, slot.getCount()) : slot.getCount();
            taken.add(slot.split(take));
            if (slot.isEmpty()) {
                carried.set(i, ItemStack.EMPTY);
            }
            if (want > 0) {
                want -= take;
                if (want <= 0) {
                    break;
                }
            }
        }
        return taken;
    }

    /** 从玩家背包里按名字取走最多 max 件（放箱子、烧东西时随身栏空着就用玩家的材料）。 */
    private List<ItemStack> takeFromInventory(ServerPlayer owner, String kind, int max) {
        List<ItemStack> taken = new ArrayList<>();
        var inventory = owner.getInventory();
        int want = max;
        for (int i = 0; i < PLAYER_INVENTORY_SLOTS; i++) {
            ItemStack slot = inventory.getItem(i);
            if (slot.isEmpty() || !matchesItemKind(slot, kind)) {
                continue;
            }
            int take = want > 0 ? Math.min(want, slot.getCount()) : slot.getCount();
            taken.add(slot.split(take));
            if (slot.isEmpty()) {
                inventory.setItem(i, ItemStack.EMPTY);
            }
            if (want > 0) {
                want -= take;
                if (want <= 0) {
                    break;
                }
            }
        }
        return taken;
    }

    private int countCarried(String kind) {
        int total = 0;
        for (ItemStack stack : carried) {
            if (!stack.isEmpty() && matchesItemKind(stack, kind)) {
                total += stack.getCount();
            }
        }
        return total;
    }

    /** 往容器里塞物品，返回没塞下的部分（容器满时）。 */
    private static ItemStack insertIntoContainer(Container container, ItemStack stack) {
        ItemStack remaining = stack.copy();
        int size = container.getContainerSize();
        for (int i = 0; i < size && !remaining.isEmpty(); i++) {
            ItemStack slot = container.getItem(i);
            if (!slot.isEmpty() && ItemStack.isSameItemSameComponents(slot, remaining)
                    && slot.getCount() < slot.getMaxStackSize()) {
                int can = Math.min(remaining.getCount(), slot.getMaxStackSize() - slot.getCount());
                slot.grow(can);
                remaining.shrink(can);
            }
        }
        for (int i = 0; i < size && !remaining.isEmpty(); i++) {
            if (container.getItem(i).isEmpty()) {
                container.setItem(i, remaining.copy());
                remaining = ItemStack.EMPTY;
            }
        }
        container.setChanged();
        return remaining;
    }

    private void dropNear(Vec3 pos, ItemStack stack) {
        ItemEntity entity = new ItemEntity(level(), pos.x, pos.y + 0.3D, pos.z, stack);
        entity.setDefaultPickUpDelay();
        level().addFreshEntity(entity);
    }

    /** 塞不进箱子也塞不进随身栏时的最后去处：掉在小七脚边，别凭空吞掉。 */
    private void stashOrDrop(ItemStack stack) {
        if (stack.isEmpty()) {
            return;
        }
        ItemStack spare = addToCarried(stack);
        if (!spare.isEmpty()) {
            dropNear(position(), spare);
        }
    }

    /* ── 附加任务：走到坐标 / 箱子 / 熔炉 / 放置 ───────────── */

    /** FOLLOW 模式下先处理已安排好的短任务；返回 true 表示这个 tick 被任务占用。 */
    private boolean tickPendingTask(ServerPlayer owner) {
        if (gotoTarget != null) {
            tickGoTo(owner);
            return true;
        }
        if (chestGoal != CHEST_NONE) {
            tickChest(owner);
            return true;
        }
        if (!smeltKind.isEmpty()) {
            tickSmelt(owner);
            return true;
        }
        if (placeLeft > 0) {
            tickPlace(owner);
            return true;
        }
        return false;
    }

    /** 朝目标走过去：-1 = 走不过去，0 = 还在路上，1 = 已经站到位。 */
    private int walkUpTo(Vec3 target, double reach, double heightTolerance) {
        if (nearHoriz(target, reach) && Math.abs(getY() - target.y) <= heightTolerance) {
            stopNavigation();
            getLookControl().setLookAt(target);
            return WALK_ARRIVED;
        }
        navigateTo(target, 1.15D);
        if (getNavigation().isDone()) {
            stallTicks++;
            if (stallTicks > 70) {
                stallTicks = 0;
                stopNavigation();
                return WALK_STUCK;
            }
        } else {
            stallTicks = 0;
        }
        return WALK_WALKING;
    }

    private void startGoTo(ServerPlayer owner, JsonObject params, String legacyTarget) {
        resetTask();
        setMode(Mode.FOLLOW);
        double x = numParam(params, "x", Double.NaN);
        double y = numParam(params, "y", Double.NaN);
        double z = numParam(params, "z", Double.NaN);
        if (Double.isNaN(x) || Double.isNaN(y) || Double.isNaN(z)) {
            double[] parsed = parseCoords(legacyTarget);
            if (parsed != null) {
                x = parsed[0];
                y = parsed[1];
                z = parsed[2];
            }
        }
        if (Double.isNaN(x) || Double.isNaN(y) || Double.isNaN(z)) {
            notifyOwner(owner, "没听清要去哪个坐标，说一下 x、y、z 三个数就好。");
            return;
        }
        BlockPos dest = new BlockPos((int) Math.floor(x), (int) Math.floor(y), (int) Math.floor(z));
        if (!level().isLoaded(dest)) {
            notifyOwner(owner, describeBlockPos(dest) + " 那边的区块还没加载，走过去要很久，先不去了。");
            return;
        }
        taskTicks = 0;
        stallTicks = 0;
        if (position().distanceToSqr(Vec3.atCenterOf(dest)) > 64.0D * 64.0D) {
            int groundY = findGroundY(dest.getX(), dest.getZ(), dest.getY());
            double landY = groundY == Integer.MIN_VALUE ? dest.getY() : groundY;
            stopNavigation();
            teleportTo(dest.getX() + 0.5D, landY, dest.getZ() + 0.5D);
            setDeltaMovement(Vec3.ZERO);
            resetFallDistance();
        }
        gotoTarget = dest;
        notifyOwner(owner, "好，往 " + describeBlockPos(dest) + " 走。");
    }

    private void tickGoTo(ServerPlayer owner) {
        taskTicks++;
        BlockPos dest = gotoTarget;
        if (taskTicks > TASK_TIMEOUT_TICKS) {
            gotoTarget = null;
            stopNavigation();
            notifyOwner(owner, "去 " + describeBlockPos(dest) + " 花的时间太久了，我停在 "
                    + describeBlockPos(blockPosition()) + "。");
            return;
        }
        int groundY = findGroundY(dest.getX(), dest.getZ(), dest.getY());
        Vec3 aim = groundY == Integer.MIN_VALUE
                ? Vec3.atCenterOf(dest)
                : new Vec3(dest.getX() + 0.5D, groundY, dest.getZ() + 0.5D);
        int walk = walkUpTo(aim, 1.8D, 2.4D);
        if (walk == WALK_STUCK) {
            gotoTarget = null;
            notifyOwner(owner, describeBlockPos(dest) + " 那边过不去，我到了 "
                    + describeBlockPos(blockPosition()) + "。");
        } else if (walk == WALK_ARRIVED) {
            gotoTarget = null;
            notifyOwner(owner, "到了，" + describeBlockPos(blockPosition()) + "。");
        }
    }

    private void tickChest(ServerPlayer owner) {
        taskTicks++;
        if (taskTicks > TASK_TIMEOUT_TICKS) {
            finishChest(owner, "跟箱子打交道花的时间太久了。");
            return;
        }
        if (chestPos == null) {
            chestPos = findNearestStorage(9);
            if (chestPos == null) {
                finishChest(owner, "附近没找到箱子或木桶。");
                return;
            }
        }
        Vec3 stand = new Vec3(chestPos.getX() + 0.5D, chestPos.getY(), chestPos.getZ() + 0.5D);
        int walk = walkUpTo(stand, 3.2D, 2.8D);
        if (walk == WALK_STUCK) {
            failedBlocks.put(chestPos.asLong(), level().getGameTime() + 300L);
            chestPos = null;
            return;
        }
        if (walk != WALK_ARRIVED) {
            return;
        }
        if (!(level().getBlockEntity(chestPos) instanceof Container container)) {
            chestPos = null;
            return;
        }
        boolean done = switch (chestGoal) {
            case CHEST_PUT -> putIntoChest(owner, container);
            case CHEST_TAKE -> takeFromChest(owner, container);
            default -> viewChest(owner, container);
        };
        if (done) {
            clearChest();
        }
    }

    private boolean putIntoChest(ServerPlayer owner, Container container) {
        List<ItemStack> goods = takeFromCarried(chestItem, chestAmount);
        String from = "随身栏";
        if (goods.isEmpty()) {
            goods = takeFromInventory(owner, chestItem, chestAmount);
            from = "你的背包";
        }
        if (goods.isEmpty()) {
            return reportChest(owner, chestItem.isEmpty()
                    ? "随身栏和你身上都空着，没东西能放进箱子。"
                    : "没找到 " + collectLabel(chestItem) + " 可以放进箱子。");
        }
        int moved = 0;
        for (ItemStack stack : goods) {
            int want = stack.getCount();
            ItemStack left = insertIntoContainer(container, stack);
            moved += want - left.getCount();
            stashOrDrop(left);
        }
        owner.inventoryMenu.broadcastChanges();
        if (moved == 0) {
            return reportChest(owner, "箱子像是满了，一件也塞不进去。");
        }
        return reportChest(owner, "把" + from + "里的 " + moved + " 件放进了箱子"
                + (chestItem.isEmpty() ? "" : "（" + collectLabel(chestItem) + "）") + "。");
    }

    private boolean takeFromChest(ServerPlayer owner, Container container) {
        int want = chestAmount > 0 ? chestAmount : 512;
        int taken = 0;
        String label = "";
        for (int i = 0; i < container.getContainerSize() && want > 0; i++) {
            ItemStack slot = container.getItem(i);
            if (slot.isEmpty() || !matchesItemKind(slot, chestItem)) {
                continue;
            }
            int take = Math.min(want, slot.getCount());
            ItemStack split = slot.split(take);
            label = split.getHoverName().getString();
            want -= take;
            taken += take;
            if (slot.isEmpty()) {
                container.setItem(i, ItemStack.EMPTY);
            }
            container.setChanged();
            stashOrDrop(split);
        }
        if (taken == 0) {
            return reportChest(owner, chestItem.isEmpty()
                    ? "箱子里什么也没有。" : "箱子里没有 " + collectLabel(chestItem) + "。");
        }
        return reportChest(owner, "从箱子里拿出 " + taken + " 件" + (label.isEmpty() ? "" : label) + "，我随身带着。");
    }

    private boolean viewChest(ServerPlayer owner, Container container) {
        StringBuilder text = new StringBuilder();
        int total = 0;
        int kinds = 0;
        for (int i = 0; i < container.getContainerSize(); i++) {
            ItemStack stack = container.getItem(i);
            if (stack.isEmpty()) {
                continue;
            }
            total += stack.getCount();
            if (kinds < 8) {
                text.append(kinds++ == 0 ? "" : "、").append(stack.getHoverName().getString())
                        .append('x').append(stack.getCount());
            }
        }
        if (total == 0) {
            return reportChest(owner, "这个箱子是空的。");
        }
        if (kinds >= 8) {
            text.append(" 等");
        }
        return reportChest(owner, "箱子里一共 " + total + " 件：" + text + "。");
    }

    private boolean reportChest(ServerPlayer owner, String message) {
        notifyOwner(owner, message);
        return true;
    }

    private void finishChest(ServerPlayer owner, String message) {
        notifyOwner(owner, message);
        clearChest();
    }

    private void clearChest() {
        chestGoal = CHEST_NONE;
        chestItem = "";
        chestAmount = 0;
        chestPos = null;
        stopNavigation();
    }

    private void tickSmelt(ServerPlayer owner) {
        taskTicks++;
        if (taskTicks > TASK_TIMEOUT_TICKS) {
            finishSmelt(owner, "找熔炉花的时间太久了。");
            return;
        }
        if (smeltPos == null) {
            smeltPos = findNearestFurnace(10);
            if (smeltPos == null) {
                finishSmelt(owner, "附近没找到熔炉、高炉或烟熏炉。");
                return;
            }
        }
        Vec3 stand = new Vec3(smeltPos.getX() + 0.5D, smeltPos.getY(), smeltPos.getZ() + 0.5D);
        int walk = walkUpTo(stand, 3.2D, 2.8D);
        if (walk == WALK_STUCK) {
            failedBlocks.put(smeltPos.asLong(), level().getGameTime() + 300L);
            smeltPos = null;
            return;
        }
        if (walk != WALK_ARRIVED) {
            return;
        }
        if (!(level().getBlockEntity(smeltPos) instanceof AbstractFurnaceBlockEntity furnace)) {
            finishSmelt(owner, "那个熔炉好像不见了。");
            return;
        }
        List<ItemStack> goods = takeFromCarried(smeltKind, smeltAmount);
        String from = "随身栏";
        if (goods.isEmpty()) {
            goods = takeFromInventory(owner, smeltKind, smeltAmount);
            from = "你的背包";
        }
        if (goods.isEmpty()) {
            finishSmelt(owner, "没找到可以烧的 " + collectLabel(smeltKind) + "。");
            return;
        }
        int moved = 0;
        String label = "";
        for (ItemStack stack : goods) {
            int want = stack.getCount();
            ItemStack left = insertFurnaceInput(furnace, stack);
            moved += want - left.getCount();
            if (!left.isEmpty()) {
                label = left.getHoverName().getString();
                stashOrDrop(left);
            }
        }
        owner.inventoryMenu.broadcastChanges();
        if (moved == 0) {
            finishSmelt(owner, "熔炉里塞不下了，先烧着里面的东西吧。");
            return;
        }
        ItemStack fuel = takeFuel();
        if (!fuel.isEmpty() && furnace.getItem(1).isEmpty()) {
            furnace.setItem(1, fuel);
        }
        furnace.setChanged();
        finishSmelt(owner, "把" + from + "里的 " + moved + " 份 " + collectLabel(smeltKind) + "放进了熔炉"
                + (fuel.isEmpty() ? "，不过手上没燃料。" : "，也塞了燃料，烧好就在里面。"));
    }

    /** 熔炉的输入槽是 0 号；塞不进去就原样退回，别把原料丢进燃料槽。 */
    private static ItemStack insertFurnaceInput(AbstractFurnaceBlockEntity furnace, ItemStack stack) {
        ItemStack slot = furnace.getItem(0);
        if (slot.isEmpty()) {
            furnace.setItem(0, stack.copy());
            furnace.setChanged();
            return ItemStack.EMPTY;
        }
        if (ItemStack.isSameItemSameComponents(slot, stack) && slot.getCount() < slot.getMaxStackSize()) {
            int can = Math.min(stack.getCount(), slot.getMaxStackSize() - slot.getCount());
            slot.grow(can);
            furnace.setChanged();
            return stack.copyWithCount(stack.getCount() - can);
        }
        return stack;
    }

    /** 随手抓一块能烧的燃料；拿不到就返回空。 */
    private ItemStack takeFuel() {
        for (String kind : new String[]{"coal", "charcoal", "planks", "log"}) {
            List<ItemStack> found = takeFromCarried(kind, 1);
            if (!found.isEmpty()) {
                return found.get(0);
            }
        }
        return ItemStack.EMPTY;
    }

    private void finishSmelt(ServerPlayer owner, String message) {
        notifyOwner(owner, message);
        smeltKind = "";
        smeltAmount = 0;
        smeltPos = null;
        stopNavigation();
    }

    private void startPlace(ServerPlayer owner, String type, int num) {
        String kind = normalizeKind(prefer(type, ""));
        if (kind.isEmpty()) {
            notifyOwner(owner, "要放什么方块呢？说一下方块名就好。");
            return;
        }
        if (countCarried(kind) == 0) {
            notifyOwner(owner, "随身栏里没有 " + collectLabel(kind) + "，先让我去收集吧。");
            return;
        }
        resetTask();
        setMode(Mode.FOLLOW);
        placeKind = kind;
        placeLeft = num;
        placePlaced = 0;
        placeTimer = 0;
        taskTicks = 0;
    }

    private void tickPlace(ServerPlayer owner) {
        taskTicks++;
        if (taskTicks > TASK_TIMEOUT_TICKS) {
            finishPlace(owner, "放得太慢了，先停下。");
            return;
        }
        if (placeLeft <= 0) {
            finishPlace(owner, "");
            return;
        }
        if (++placeTimer < 8) {
            return;
        }
        placeTimer = 0;
        if (countCarried(placeKind) == 0) {
            finishPlace(owner, "材料用完了。");
            return;
        }
        BlockPos spot = findPlaceSpot();
        if (spot == null) {
            finishPlace(owner, "附近没有能放方块的空位。");
            return;
        }
        List<ItemStack> one = takeFromCarried(placeKind, 1);
        if (one.isEmpty()) {
            finishPlace(owner, "材料用完了。");
            return;
        }
        ItemStack stack = one.get(0);
        if (!(stack.getItem() instanceof BlockItem blockItem)) {
            stashOrDrop(stack);
            finishPlace(owner, stack.getHoverName().getString() + " 不是能直接放的方块。");
            return;
        }
        BlockState placing = blockItem.getBlock().defaultBlockState();
        BlockState replaced = level().getBlockState(spot);
        level().setBlockAndUpdate(spot, placing);
        level().levelEvent(null, 2001, spot, Block.getId(replaced));
        placePlaced++;
        placeLeft--;
        getLookControl().setLookAt(Vec3.atCenterOf(spot));
        if (placeLeft <= 0) {
            finishPlace(owner, "");
        }
    }

    private void finishPlace(ServerPlayer owner, String reason) {
        String kind = placeKind;
        int placed = placePlaced;
        placeKind = "";
        placeLeft = 0;
        placePlaced = 0;
        placeTimer = 0;
        if (placed <= 0 && reason.isEmpty()) {
            return;
        }
        notifyOwner(owner, "在脚边放下了 " + placed + " 个" + collectLabel(kind)
                + (reason.isEmpty() ? "。" : "，" + reason));
    }

    /** 小七身旁一圈里找一格空气、脚下有实块的位置。 */
    private BlockPos findPlaceSpot() {
        BlockPos origin = blockPosition();
        for (int r = 1; r <= 3; r++) {
            for (int dx = -r; dx <= r; dx++) {
                for (int dz = -r; dz <= r; dz++) {
                    if (Math.abs(dx) != r && Math.abs(dz) != r) {
                        continue;
                    }
                    BlockPos pos = origin.offset(dx, 0, dz);
                    BlockState state = level().getBlockState(pos);
                    if (!state.isAir()) {
                        continue;
                    }
                    BlockPos below = pos.below();
                    BlockState ground = level().getBlockState(below);
                    if (ground.isAir() || ground.getCollisionShape(level(), below).isEmpty()) {
                        continue;
                    }
                    return pos;
                }
            }
        }
        return null;
    }

    /* ── 交给玩家 / 丢弃 / 说话 ───────────────────────────── */

    private void giveFromCarried(ServerPlayer owner, String kind, int num) {
        List<ItemStack> goods = takeFromCarried(kind, num);
        if (goods.isEmpty()) {
            notifyOwner(owner, kind.isEmpty() ? "随身栏是空的。" : "随身栏里没有 " + collectLabel(kind) + "。");
            return;
        }
        int moved = 0;
        String label = "";
        for (ItemStack stack : goods) {
            label = stack.getHoverName().getString();
            ItemStack left = giveToPlayer(owner, stack);
            moved += stack.getCount() - left.getCount();
            if (!left.isEmpty()) {
                dropNear(owner.position(), left);
            }
        }
        owner.inventoryMenu.broadcastChanges();
        owner.containerMenu.broadcastChanges();
        notifyOwner(owner, "给你 " + moved + " 件" + (label.isEmpty() ? "东西" : label) + "。");
    }

    private void discardCarried(ServerPlayer owner, String kind, int num) {
        List<ItemStack> goods = takeFromCarried(kind, num);
        if (goods.isEmpty()) {
            notifyOwner(owner, kind.isEmpty() ? "随身栏是空的。" : "随身栏里没有 " + collectLabel(kind) + "。");
            return;
        }
        int total = 0;
        String label = "";
        for (ItemStack stack : goods) {
            label = stack.getHoverName().getString();
            total += stack.getCount();
            dropNear(position(), stack);
        }
        notifyOwner(owner, "丢掉了 " + total + " 件" + (label.isEmpty() ? "东西" : label) + "，掉在我脚边。");
    }

    /** 让小七在附近玩家的聊天框里说一句话。 */
    private void speak(ServerPlayer owner, String text) {
        if (text == null || text.isBlank()) {
            notifyOwner(owner, "想让我说什么呢？");
            return;
        }
        String line = text.length() > 120 ? text.substring(0, 120) : text;
        Component message = Component.literal("§d[小七] §f" + line);
        for (ServerPlayer viewer : level().getEntitiesOfClass(ServerPlayer.class,
                owner.getBoundingBox().inflate(24.0D))) {
            viewer.sendSystemMessage(message);
        }
        CompanionResults.push("小七说：" + line);
    }

    /* ── 找容器 / 熔炉 ───────────────────────────────────── */

    private BlockPos findNearestStorage(int radius) {
        return findNearestWhere(radius, pos -> {
            Block block = level().getBlockState(pos).getBlock();
            return (block == Blocks.CHEST || block == Blocks.TRAPPED_CHEST || block == Blocks.BARREL)
                    && level().getBlockEntity(pos) instanceof Container;
        });
    }

    private BlockPos findNearestFurnace(int radius) {
        return findNearestWhere(radius, pos -> {
            Block block = level().getBlockState(pos).getBlock();
            return (block == Blocks.FURNACE || block == Blocks.BLAST_FURNACE || block == Blocks.SMOKER)
                    && level().getBlockEntity(pos) instanceof AbstractFurnaceBlockEntity;
        });
    }

    private BlockPos findNearestWhere(int radius, java.util.function.Predicate<BlockPos> test) {
        BlockPos origin = blockPosition();
        BlockPos best = null;
        double bestDist = Double.MAX_VALUE;
        long now = level().getGameTime();
        for (int dx = -radius; dx <= radius; dx++) {
            for (int dy = -4; dy <= 5; dy++) {
                for (int dz = -radius; dz <= radius; dz++) {
                    BlockPos pos = origin.offset(dx, dy, dz);
                    Long failedUntil = failedBlocks.get(pos.asLong());
                    if (failedUntil != null && failedUntil > now) {
                        continue;
                    }
                    if (!test.test(pos)) {
                        continue;
                    }
                    double dist = distanceToSqr(pos.getX() + 0.5D, pos.getY() + 0.5D, pos.getZ() + 0.5D);
                    if (dist < bestDist) {
                        bestDist = dist;
                        best = pos;
                    }
                }
            }
        }
        return best == null ? null : best.immutable();
    }

    private void resetTask() {
        collectKind = "";
        collectWanted = 0;
        collectDone = 0;
        collectFinishing = false;
        targetBlock = null;
        targetItem = null;
        miningTicks = 0;
        miningNeeded = 0;
        blockAttemptTicks = 0;
        blockFailures = 0;
        dropWaitTicks = 0;
        pickupIdleTicks = 0;
        taskTicks = 0;
        noTargetTicks = 0;
        fightTarget = null;
        wanderTarget = null;
        wanderTimer = 0;
        wanderCooldown = 0;
        placeKind = "";
        placeLeft = 0;
        gotoTarget = null;
        gotoTeleported = false;
        chestGoal = CHEST_NONE;
        chestItem = "";
        chestAmount = 0;
        chestPos = null;
        smeltKind = "";
        smeltAmount = 0;
        smeltPos = null;
        fightKind = "";
        wanderRadius = 10;
        pickupWanted = 0;
        pickupDone = 0;
        stallTicks = 0;
        placePlaced = 0;
        placeTimer = 0;
        failedBlocks.clear();
        stopNavigation();
        clearWork();
    }

    /* ── 合成（服务端直接操作，不接管玩家） ─────────────── */

    private void craftForOwner(ServerPlayer owner, String itemId, int count) {
        if (itemId == null || itemId.isBlank()) {
            notifyOwner(owner, "要做的东西没听清，告诉我物品名，比如「做一把石镐」。");
            return;
        }
        ResourceLocation key = ResourceLocation.tryParse(itemId.trim());
        Item item = key == null ? null : BuiltInRegistries.ITEM.get(key);
        if (item == null) {
            notifyOwner(owner, "我不认识这个物品：" + itemId + "。");
            return;
        }
        Recipe<?> recipe = findCraftRecipe(item);
        if (recipe == null) {
            notifyOwner(owner, "没找到 " + labelOfItem(item) + " 的 2×2 合成配方（3×3 要在工作台做）。");
            return;
        }
        if (!recipe.canCraftInDimensions(2, 2)) {
            notifyOwner(owner, labelOfItem(item) + " 要在工作台（3×3）里合成，我在随身 2×2 里做不了。");
            return;
        }
        int crafted = 0;
        for (int n = 0; n < count; n++) {
            if (!consumeIngredients(owner, recipe)) {
                if (crafted == 0) {
                    notifyOwner(owner, "材料不够，做不了 " + labelOfItem(item) + "。");
                }
                break;
            }
            ItemStack result = recipe.getResultItem(level().registryAccess()).copy();
            if (result.isEmpty()) {
                break;
            }
            ItemStack leftover = giveToPlayer(owner, result);
            if (!leftover.isEmpty()) {
                ItemEntity drop = new ItemEntity(level(), owner.getX(), owner.getY() + 0.4D, owner.getZ(), leftover);
                drop.setDefaultPickUpDelay();
                level().addFreshEntity(drop);
            }
            crafted++;
        }
        if (crafted > 0) {
            owner.inventoryMenu.broadcastChanges();
            owner.containerMenu.broadcastChanges();
            notifyOwner(owner, "做好了：" + labelOfItem(item) + " x" + crafted + "。");
        }
    }

    private Recipe<?> findCraftRecipe(Item item) {
        Recipe<?> fallback = null;
        for (var holder : level().getRecipeManager().getAllRecipesFor(RecipeType.CRAFTING)) {
            CraftingRecipe recipe = holder.value();
            ItemStack result;
            try {
                result = recipe.getResultItem(level().registryAccess());
            } catch (RuntimeException e) {
                continue;
            }
            if (result.isEmpty() || !result.is(item)) {
                continue;
            }
            if (!recipe.canCraftInDimensions(2, 2)) {
                continue;
            }
            if ("minecraft".equals(holder.id().getNamespace())) {
                return recipe;
            }
            if (fallback == null) {
                fallback = recipe;
            }
        }
        return fallback;
    }

    private String labelOfItem(Item item) {
        try {
            return new ItemStack(item).getHoverName().getString();
        } catch (RuntimeException e) {
            return item.toString();
        }
    }

    private boolean consumeIngredients(ServerPlayer owner, Recipe<?> recipe) {
        List<ItemStack> slots = new ArrayList<>();
        var inventory = owner.getInventory();
        for (int i = 0; i < PLAYER_INVENTORY_SLOTS; i++) {
            ItemStack stack = inventory.getItem(i);
            if (!stack.isEmpty()) {
                slots.add(stack);
            }
        }
        for (ItemStack stack : carried) {
            if (!stack.isEmpty()) {
                slots.add(stack);
            }
        }
        List<ItemStack> chosen = new ArrayList<>();
        for (Ingredient ingredient : recipe.getIngredients()) {
            if (ingredient.isEmpty()) {
                continue;
            }
            ItemStack pick = null;
            for (ItemStack stack : slots) {
                if (stack.isEmpty() || !ingredient.test(stack)) {
                    continue;
                }
                int used = 0;
                for (ItemStack picked : chosen) {
                    if (picked == stack) {
                        used++;
                    }
                }
                if (stack.getCount() > used) {
                    pick = stack;
                    break;
                }
            }
            if (pick == null) {
                return false;
            }
            chosen.add(pick);
        }
        for (ItemStack stack : chosen) {
            stack.shrink(1);
        }
        return true;
    }

    /* ── 移动 / 寻路 / 传送 ─────────────────────────────── */

    private void navigateTo(Vec3 target, double speed) {
        if (navTarget == null || navTarget.distanceToSqr(target) > 2.25D || getNavigation().isDone()) {
            if (getNavigation().moveTo(target.x, target.y, target.z, speed)) {
                navTarget = target;
            } else {
                navTarget = null;
            }
        }
    }

    private void stopNavigation() {
        if (!getNavigation().isDone()) {
            getNavigation().stop();
        }
        navTarget = null;
        stuckTicks = 0;
        moveCheckTicks = 0;
    }

    private boolean nearHoriz(Vec3 target, double distance) {
        double dx = target.x - getX();
        double dz = target.z - getZ();
        return dx * dx + dz * dz <= distance * distance;
    }

    private void updateMovementState() {
        if (!hasLastPos) {
            lastX = getX();
            lastY = getY();
            lastZ = getZ();
            hasLastPos = true;
            return;
        }
        double horizontal = Math.hypot(getX() - lastX, getZ() - lastZ);
        lastX = getX();
        lastY = getY();
        lastZ = getZ();
        boolean moving = horizontal > 0.02D;
        boolean running = horizontal > 0.19D;
        if (getEntityData().get(DATA_MOVING) != moving) {
            getEntityData().set(DATA_MOVING, moving);
        }
        if (getEntityData().get(DATA_RUNNING) != running) {
            getEntityData().set(DATA_RUNNING, running);
        }
    }

    private void updateStuck() {
        if (navTarget == null || getNavigation().isDone()) {
            movedReset();
            return;
        }
        moveCheckTicks++;
        if (moveCheckTicks < 15) {
            return;
        }
        moveCheckTicks = 0;
        double moved = Math.hypot(getX() - stuckX, getZ() - stuckZ);
        if (moved < 0.4D) {
            stuckTicks++;
            if (onGround()) {
                getJumpControl().jump();
            }
            if (stuckTicks >= 4) {
                stopNavigation();
            }
        } else {
            stuckTicks = 0;
        }
        stuckX = getX();
        stuckZ = getZ();
    }

    private void movedReset() {
        stuckTicks = 0;
        moveCheckTicks = 0;
        stuckX = getX();
        stuckZ = getZ();
    }

    /** 传送到玩家身边最近的空地（同一维度）。 */
    public void teleportNearOwner(ServerPlayer owner) {
        if (level().isClientSide) {
            return;
        }
        if (owner.level() != level()) {
            CompanionServer.relocateForOwner(owner, this);
            return;
        }
        Vec3 spot = findSpawnSpot(owner, this);
        stopNavigation();
        resetTaskAfterTeleport();
        teleportTo(spot.x, spot.y, spot.z);
        setDeltaMovement(Vec3.ZERO);
        resetFallDistance();
        if (owner.level() instanceof ServerLevel serverLevel) {
            serverLevel.playSound(null, spot.x, spot.y, spot.z,
                    net.minecraft.sounds.SoundEvents.ENDERMAN_TELEPORT,
                    net.minecraft.sounds.SoundSource.NEUTRAL, 0.6F, 1.4F);
        }
        getLookControl().setLookAt(owner, 30.0F, 30.0F);
    }

    private void resetTaskAfterTeleport() {
        targetBlock = null;
        targetItem = null;
        miningTicks = 0;
        miningNeeded = 0;
        dropWaitTicks = 0;
        wanderTarget = null;
        wanderTimer = 0;
        fightTarget = null;
        clearWork();
    }

    /** 在玩家周围找一块能站人的安全落点；找不到就退回玩家脚下。 */
    public static Vec3 findSpawnSpot(ServerPlayer owner, Entity entity) {
        RandomSource random = owner.getRandom();
        for (int attempt = 0; attempt < 16; attempt++) {
            double angle = random.nextDouble() * Math.PI * 2.0D;
            double radius = 1.4D + random.nextDouble() * 1.6D;
            double x = owner.getX() + Math.cos(angle) * radius;
            double z = owner.getZ() + Math.sin(angle) * radius;
            double y = owner.getY();
            BlockPos pos = BlockPos.containing(x, y, z);
            if (isStandable(owner.level(), pos)) {
                return new Vec3(x, y, z);
            }
        }
        return owner.position();
    }

    private static boolean isStandable(Level level, BlockPos pos) {
        BlockState below = level.getBlockState(pos.below());
        BlockState at = level.getBlockState(pos);
        BlockState above = level.getBlockState(pos.above());
        if (!below.getFluidState().isEmpty() || below.isAir()) {
            return false;
        }
        if (below.getCollisionShape(level, pos.below()).isEmpty()) {
            return false;
        }
        return at.getCollisionShape(level, pos).isEmpty()
                && above.getCollisionShape(level, pos.above()).isEmpty()
                && at.getFluidState().isEmpty() && above.getFluidState().isEmpty();
    }

    private void notifyOwner(ServerPlayer owner, String message) {
        if (owner != null) {
            owner.sendSystemMessage(Component.literal("§d[小七] §f" + message));
            // 同一句话也是启动器侧的「自动播报」：下一轮对话时伙伴看得到执行结果。
            CompanionResults.push(message);
        }
    }

    /** 客户端上报状态用：模式 + 随身栏摘要（在服务端线程生成）。 */
    public String describeSelf() {
        StringBuilder text = new StringBuilder("小七当前模式=").append(mode().label);
        Map<String, Integer> counts = new java.util.LinkedHashMap<>();
        int total = 0;
        for (ItemStack stack : carried) {
            if (stack.isEmpty()) {
                continue;
            }
            total += stack.getCount();
            counts.merge(stack.getHoverName().getString(), stack.getCount(), Integer::sum);
        }
        if (total == 0) {
            return text.append("；随身栏是空的").toString();
        }
        text.append("；随身栏 ").append(total).append(" 件：");
        int shown = 0;
        for (Map.Entry<String, Integer> entry : counts.entrySet()) {
            if (shown >= 6) {
                text.append(" 等");
                break;
            }
            text.append(shown++ == 0 ? "" : "、").append(entry.getKey()).append('x').append(entry.getValue());
        }
        return text.toString();
    }

    /* ── GeckoLib 动画 ───────────────────────────────────── */

    @Override
    public AnimatableInstanceCache getAnimatableInstanceCache() {
        return geoCache;
    }

    @Override
    public void registerControllers(AnimatableManager.ControllerRegistrar controllers) {
        controllers.add(new AnimationController<>(this, "movement", 4, XiaoqiEntity::movementAnimation));
        controllers.add(new AnimationController<>(this, "work", 3, XiaoqiEntity::workAnimation));
    }

    private static PlayState movementAnimation(AnimationState<XiaoqiEntity> state) {
        XiaoqiEntity entity = state.getAnimatable();
        int work = entity.getWork();
        if (work != WORK_NONE && work != WORK_ATTACK) {
            return PlayState.STOP;
        }
        if (entity.isMoving()) {
            state.setControllerSpeed(entity.isRunning() ? 1.15F : 1.0F);
            return state.setAndContinue(RawAnimation.begin().thenLoop(entity.isRunning() ? "run" : "walk"));
        }
        return state.setAndContinue(RawAnimation.begin().thenLoop("idle_whale"));
    }

    private static PlayState workAnimation(AnimationState<XiaoqiEntity> state) {
        return switch (state.getAnimatable().getWork()) {
            case WORK_MINE -> state.setAndContinue(RawAnimation.begin().thenLoop("mine"));
            case WORK_HAMMER, WORK_ATTACK -> state.setAndContinue(RawAnimation.begin().thenLoop("hammer"));
            case WORK_WATER -> state.setAndContinue(RawAnimation.begin().thenLoop("water"));
            default -> PlayState.STOP;
        };
    }
}