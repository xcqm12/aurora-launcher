package me.aurora.companionexp;

import java.util.ArrayList;
import java.util.List;

import com.google.gson.JsonObject;

import net.minecraft.server.MinecraftServer;
import net.minecraft.server.level.ServerLevel;
import net.minecraft.server.level.ServerPlayer;
import net.minecraft.world.entity.EntitySpawnReason;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.phys.Vec3;

/**
 * 服务端的小七管理：进世界时在玩家身边生成、跨维度迁移、离线清理、接收动作指令。
 *
 * <p>小七是真正注册在服务端的独立实体，不依赖也不操控玩家角色；单人世界由集成服务端
 * 运行，多人服务器若没有安装本模组则客户端会自动退化为本地幽灵。</p>
 */
public final class CompanionServer {
    private CompanionServer() {
    }

    /** 玩家登录 / 重生 / 换维度后调用：确保其身边有一只小七。 */
    public static XiaoqiEntity ensureCompanion(ServerPlayer player) {
        if (player == null || player.level().isClientSide) {
            return null;
        }
        MinecraftServer server = player.level().getServer();
        if (server == null) {
            return null;
        }
        List<XiaoqiEntity> owned = collectOwned(server, player);
        XiaoqiEntity keep = null;
        List<XiaoqiEntity> stale = new ArrayList<>();
        for (XiaoqiEntity companion : owned) {
            if (keep == null && companion.level() == player.level()) {
                keep = companion;
            } else {
                stale.add(companion);
            }
        }
        if (keep == null) {
            keep = spawnNew(player, server);
            if (keep == null) {
                return null;
            }
            for (XiaoqiEntity old : stale) {
                keep.copyCarriedFrom(old);
            }
        } else {
            for (XiaoqiEntity old : stale) {
                keep.absorbCarriedFrom(old);
            }
            if (keep.distanceTo(player) > 10.0D) {
                keep.teleportNearOwner(player);
            }
        }
        for (XiaoqiEntity old : stale) {
            old.discard();
        }
        return keep;
    }

    /** 跨维度 / 重生时把随身物品带到新世界里的小七身上，并移除旧实体。 */
    public static void relocateForOwner(ServerPlayer owner, XiaoqiEntity old) {
        if (owner == null || old == null || old.level().isClientSide) {
            return;
        }
        XiaoqiEntity keep = ensureCompanion(owner);
        if (keep != null && old != keep && !old.isRemoved()) {
            keep.absorbCarriedFrom(old);
            old.discard();
        }
    }

    /** 处理客户端发来的动作指令。 */
    public static void handleAction(ServerPlayer player, String action, String target, int count) {
        handleAction(player, action, target, count, null);
    }

    /** 带结构化参数的版本：params 是模型写来的，缺省时回退到 target / count。 */
    public static void handleAction(ServerPlayer player, String action, String target, int count, JsonObject params) {
        if (player == null || player.level().isClientSide) {
            return;
        }
        XiaoqiEntity companion = ensureCompanion(player);
        if (companion != null) {
            companion.handleServerAction(player, action, target, count, params);
        }
    }

    /** 玩家退出世界：把随身物品交给玩家并移除小七（下次登录重新生成）。 */
    public static void removeFor(ServerPlayer player) {
        if (player == null || player.level().isClientSide) {
            return;
        }
        MinecraftServer server = player.level().getServer();
        if (server == null) {
            return;
        }
        for (XiaoqiEntity companion : collectOwned(server, player)) {
            if (companion.level() == player.level()) {
                companion.deliverCarried(player);
            }
            companion.discard();
        }
    }

    private static XiaoqiEntity spawnNew(ServerPlayer player, MinecraftServer server) {
        ServerLevel level = (ServerLevel) player.level();
        XiaoqiEntity companion = XiaoqiMod.XIAOQI.create(level, EntitySpawnReason.COMMAND);
        if (companion == null) {
            return null;
        }
        companion.setOwnerUUID(player.getUUID());
        companion.setMode(XiaoqiEntity.Mode.FOLLOW);
        Vec3 spot = XiaoqiEntity.findSpawnSpot(player, companion);
        companion.moveTo(spot.x, spot.y, spot.z, player.getYRot(), 0.0F);
        level.addFreshEntity(companion);
        return companion;
    }

    private static List<XiaoqiEntity> collectOwned(MinecraftServer server, ServerPlayer player) {
        List<XiaoqiEntity> found = new ArrayList<>();
        for (ServerLevel level : server.getAllLevels()) {
            for (Entity entity : level.getAllEntities()) {
                if (entity instanceof XiaoqiEntity companion && companion.isOwnedBy(player)) {
                    found.add(companion);
                }
            }
        }
        return found;
    }
}