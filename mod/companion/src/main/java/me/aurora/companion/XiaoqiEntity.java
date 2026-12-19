package me.aurora.companion;

import net.minecraft.nbt.CompoundTag;
import net.minecraft.network.syncher.SynchedEntityData;
import net.minecraft.world.entity.EntityType;
import net.minecraft.world.entity.Mob;
import net.minecraft.world.entity.ai.attributes.AttributeSupplier;
import net.minecraft.world.entity.ai.attributes.Attributes;
import net.minecraft.world.level.Level;
import net.minecraft.world.phys.Vec3;

import software.bernie.geckolib.animatable.GeoEntity;
import software.bernie.geckolib.animatable.instance.AnimatableInstanceCache;
import software.bernie.geckolib.animation.AnimatableManager;
import software.bernie.geckolib.animation.AnimationController;
import software.bernie.geckolib.animation.AnimationState;
import software.bernie.geckolib.animation.PlayState;
import software.bernie.geckolib.animation.RawAnimation;
import software.bernie.geckolib.util.GeckoLibUtil;

/**
 * 小七的实体本体：只在客户端世界里存在的跟随实体，外观是银铃（GLM 狐娘）模型。
 *
 * <p>不跑原版 AI、不参与存档与物理；位置由 {@link AuroraCompanionClient} 每 tick 设置的
 * 锚点驱动，动画走 GeckoLib（走路 / 跑步 / 待机 / 挖掘 / 敲打 / 浇水 / 攻击）。</p>
 */
public class XiaoqiEntity extends Mob implements GeoEntity {
    /** 跟随模式：跟随 / 停下。 */
    public enum Mode {
        FOLLOW("跟随"),
        STOP("待命");

        public final String label;

        Mode(String label) {
            this.label = label;
        }
    }

    /** 动作通道：0 = 无，1 = 挖矿，2 = 敲打（砍/锤），3 = 浇水，4 = 攻击。 */
    public static final int WORK_NONE = 0;
    public static final int WORK_MINE = 1;
    public static final int WORK_HAMMER = 2;
    public static final int WORK_WATER = 3;
    public static final int WORK_ATTACK = 4;

    private final AnimatableInstanceCache geoCache = GeckoLibUtil.createInstanceCache(this);

    private Mode mode = Mode.FOLLOW;
    /** 锚点由客户端逻辑每 tick 设置；实体只平滑趋近它。 */
    private Vec3 anchor = Vec3.ZERO;
    private boolean lookingAtPlayer = false;
    private boolean moving = false;
    private boolean running = false;
    private int work = WORK_NONE;
    private int workTicks = 0;
    /** 由 {@link AuroraCompanionClient} 每客户端 tick 推进的动画时钟（不依赖实体是否被世界 tick）。 */
    private int animTicks = 0;

    public XiaoqiEntity(EntityType<? extends XiaoqiEntity> type, Level level) {
        super(type, level);
        setNoGravity(true);       // 幽灵：不受重力，跟随锚点
        setSilent(true);          // 不发出声音
        setInvulnerable(true);    // 不受伤害
        setPersistenceRequired();
    }

    public static AttributeSupplier.Builder createAttributes() {
        return Mob.createMobAttributes()
                .add(Attributes.MAX_HEALTH, 20.0D)
                .add(Attributes.MOVEMENT_SPEED, 0.3D);
    }

    /* ── 客户端控制接口 ─────────────────────────────────── */

    public Mode mode() {
        return mode;
    }

    public void setMode(Mode mode) {
        this.mode = mode;
    }

    public void setAnchor(Vec3 anchor) {
        this.anchor = anchor;
    }

    public void setLookingAtPlayer(boolean lookingAtPlayer) {
        this.lookingAtPlayer = lookingAtPlayer;
    }

    public void setRunning(boolean running) {
        this.running = running;
    }

    public boolean isMoving() {
        return moving;
    }

    public int getWork() {
        return work;
    }

    /** 设置当前表演动作（时长由调用方给的 tick 数决定）。 */
    public void setWork(int work, int ticks) {
        if (work == WORK_NONE) {
            this.work = WORK_NONE;
            this.workTicks = 0;
            return;
        }
        this.work = work;
        this.workTicks = Math.max(1, ticks);
    }

    public void clearWork() {
        this.work = WORK_NONE;
        this.workTicks = 0;
    }

    /* ── 实体行为：完全由锚点驱动 ───────────────────────── */

    @Override
    public void tick() {
        super.tick();
    }

    /**
     * 由 {@link AuroraCompanionClient} 在客户端 tick 调用：推进位置/朝向/动作与动画时钟。
     *
     * @param lookTarget 非 null 时转向该点（玩家眼睛位置）
     */
    public void clientTick(Vec3 lookTarget) {
        animTicks++;
        if (!level().isClientSide) {
            return;
        }
        Vec3 delta = anchor.subtract(position());
        double distance = delta.length();
        moving = distance > 0.06D;
        if (distance > 0.0001D) {
            Vec3 step = distance > 0.45D ? delta.normalize().scale(0.45D) : delta;
            setPos(getX() + step.x, getY() + step.y, getZ() + step.z);
        }
        if (lookingAtPlayer && lookTarget != null) {
            faceToward(lookTarget);
        } else {
            yBodyRot = getYRot();
            yHeadRot = getYRot();
        }
        if (work != WORK_NONE && --workTicks <= 0) {
            work = WORK_NONE;
        }
    }

    @Override
    public double getTick(Object entity) {
        return animTicks;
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

    @Override
    protected void registerGoals() {
        // 不注册任何原版 AI
    }

    @Override
    public void aiStep() {
        // 覆盖：不做原版移动/重力/水/岩浆逻辑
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
    protected void defineSynchedData(SynchedEntityData.Builder builder) {
        super.defineSynchedData(builder);
    }

    @Override
    public void readAdditionalSaveData(CompoundTag tag) {
    }

    @Override
    public void addAdditionalSaveData(CompoundTag tag) {
    }

    /* ── GeckoLib 动画 ─────────────────────────────────── */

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
        int work = entity.work;
        if (work != WORK_NONE && work != WORK_ATTACK) {
            return PlayState.STOP;
        }
        if (entity.moving) {
            state.setControllerSpeed(entity.running ? 1.15F : 1.0F);
            return state.setAndContinue(RawAnimation.begin().thenLoop(entity.running ? "run" : "walk"));
        }
        return state.setAndContinue(RawAnimation.begin().thenLoop("idle_whale"));
    }

    private static PlayState workAnimation(AnimationState<XiaoqiEntity> state) {
        return switch (state.getAnimatable().work) {
            case WORK_MINE -> state.setAndContinue(RawAnimation.begin().thenLoop("mine"));
            case WORK_HAMMER, WORK_ATTACK -> state.setAndContinue(RawAnimation.begin().thenLoop("hammer"));
            case WORK_WATER -> state.setAndContinue(RawAnimation.begin().thenLoop("water"));
            default -> PlayState.STOP;
        };
    }
}
