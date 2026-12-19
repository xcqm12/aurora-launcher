package me.aurora.companionexp;

import java.util.Comparator;
import java.util.List;

import net.minecraft.client.Minecraft;
import net.minecraft.client.player.LocalPlayer;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.Holder;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.resources.ResourceLocation;
import net.minecraft.tags.BlockTags;
import net.minecraft.tags.ItemTags;
import net.minecraft.world.InteractionHand;
import net.minecraft.world.entity.LivingEntity;
import net.minecraft.world.entity.monster.Monster;
import net.minecraft.world.inventory.ClickType;
import net.minecraft.world.inventory.InventoryMenu;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.crafting.display.RecipeDisplay;
import net.minecraft.world.item.crafting.display.RecipeDisplayEntry;
import net.minecraft.world.item.crafting.display.RecipeDisplayId;
import net.minecraft.world.item.crafting.display.ShapedCraftingRecipeDisplay;
import net.minecraft.world.item.crafting.display.ShapelessCraftingRecipeDisplay;
import net.minecraft.world.item.crafting.display.SlotDisplay;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.phys.AABB;
import net.minecraft.world.phys.Vec3;

/**
 * 小七的「帮忙干活」执行器：真实地操作本地玩家的客户端输入 / 发包。
 *
 * <p>动作来自启动器 Rust 侧对玩家话语的解析（/chat 响应里的 action/target/count）：
 * <ul>
 *   <li>{@code collect}：找附近的树/石头/矿石，走过去用玩家自己的挖掘流程挖下来并捡掉落；</li>
 *   <li>{@code fight}：找附近的敌对生物，走过去按攻击冷却挥砍；</li>
 *   <li>{@code craft}：从客户端配方书里找 2×2 配方，请求服务器摆放后点击结果槽合成；</li>
 *   <li>{@code auto}：自主游玩模式——自动打怪、砍树挖石、用木板合成木棍/工作台。</li>
 * </ul>
 * 所有动作都走玩家正常输入与客户端数据包，不改服务端规则，也不在多人服务器里作弊。</p>
 */
public final class CompanionBot {
    private enum Task { NONE, COLLECT, FIGHT, CRAFT }

    private static Task task = Task.NONE;
    private static String targetKind = "";
    private static int wanted = 1;
    private static int done = 0;
    private static int taskTicks = 0;

    private static BlockPos targetBlock = null;
    private static BlockPos pickupPos = null;
    private static int pickupTicks = 0;
    private static boolean miningStarted = false;
    private static Direction miningFace = Direction.UP;
    private static int miningTicks = 0;

    private static int targetEntityId = -1;

    private static int craftPhase = 0;
    private static int craftWait = 0;

    private static boolean autoMode = false;
    private static int autoCooldown = 0;

    private static Vec3 stuckCheckPos = null;
    private static int moveCheckTicks = 0;
    private static int stuckTicks = 0;
    private static int jumpTicks = 0;

    private static final int TASK_TIMEOUT_TICKS = 20 * 45;

    private CompanionBot() {
    }

    public static boolean isAutoMode() {
        return autoMode;
    }

    /* ── 指令入口（/chat 响应的 action） ─────────────────────────── */

    public static void handleAction(String action, String target, int count) {
        Minecraft mc = Minecraft.getInstance();
        if (mc.player == null || mc.level == null || mc.gameMode == null) {
            return;
        }
        String act = action == null ? "" : action.trim().toLowerCase();
        switch (act) {
            case "follow" -> {
                autoMode = false;
                resetTask();
                XiaoqiClient.setFollowerMode(XiaoqiEntity.Mode.FOLLOW);
            }
            case "stop" -> {
                autoMode = false;
                resetTask();
                XiaoqiClient.setFollowerMode(XiaoqiEntity.Mode.STOP);
            }
            case "come" -> XiaoqiClient.bringFollowerToPlayer();
            case "look" -> XiaoqiClient.lookAtPlayer(100);
            case "collect" -> {
                autoMode = false;
                beginCollect(target == null ? "" : target, Math.max(1, count));
            }
            case "fight" -> {
                autoMode = false;
                beginFight();
            }
            case "craft" -> {
                autoMode = false;
                beginCraft(target == null ? "" : target, Math.max(1, count));
            }
            case "auto" -> {
                autoMode = !autoMode;
                resetTask();
                autoCooldown = 10;
                XiaoqiClient.say(autoMode
                        ? "好，我自己去玩啦——打怪、砍树、挖石头、做工具都会顺手做。"
                        : "好，我先不自己动了，跟着你。");
            }
            default -> {
            }
        }
    }

    public static void reset() {
        autoMode = false;
        resetTask();
    }

    /* ── 每客户端 tick 推进 ─────────────────────────────────────── */

    public static void tick(Minecraft mc) {
        LocalPlayer player = mc.player;
        if (player == null || mc.level == null || mc.gameMode == null) {
            return;
        }
        if (task != Task.NONE) {
            taskTicks++;
            if (taskTicks > TASK_TIMEOUT_TICKS) {
                finish("这件事花的时间有点久，我先停下了。");
                return;
            }
            switch (task) {
                case COLLECT -> tickCollect(mc, player);
                case FIGHT -> tickFight(mc, player);
                case CRAFT -> tickCraft(mc, player);
                default -> {
                }
            }
            return;
        }
        if (autoMode) {
            tickAuto(mc, player);
        }
    }

    /* ── 收集材料 ─────────────────────────────────────────────── */

    private static void beginCollect(String kind, int count) {
        String k = kind == null ? "" : kind.trim().toLowerCase();
        if (k.isEmpty() || k.equals("wood") || k.equals("木材")) {
            k = "log";
        }
        resetTask();
        task = Task.COLLECT;
        targetKind = k;
        wanted = Math.max(1, count);
        done = 0;
        taskTicks = 0;
        XiaoqiClient.say("好，我去收集" + collectLabel(k) + "。");
    }

    private static void tickCollect(Minecraft mc, LocalPlayer player) {
        if (mc.level == null || mc.gameMode == null) {
            resetTask();
            return;
        }
        if (pickupTicks > 0) {
            pickupTicks--;
            if (pickupPos != null) {
                Vec3 center = new Vec3(pickupPos.getX() + 0.5, pickupPos.getY() + 0.5, pickupPos.getZ() + 0.5);
                walkToward(mc, player, center, 0.7);
            }
            return;
        }
        if (targetBlock == null) {
            BlockPos found = findNearestBlock(mc.level, player, targetKind, 14);
            if (found == null) {
                finish(done > 0 ? "先收集到 " + done + " 份" + collectLabel(targetKind) + "。"
                        : "附近没找到可以收集的" + collectLabel(targetKind) + "。");
                return;
            }
            targetBlock = found;
            miningStarted = false;
            stuckTicks = 0;
            stuckCheckPos = null;
            moveCheckTicks = 0;
        }
        Vec3 center = new Vec3(targetBlock.getX() + 0.5, targetBlock.getY() + 0.5, targetBlock.getZ() + 0.5);
        if (!miningStarted) {
            boolean arrived = walkToward(mc, player, center, 2.7);
            if (stuckTicks > 8) {
                // 走不过去，换一块
                targetBlock = null;
                stuckTicks = 0;
                return;
            }
            if (!arrived) {
                return;
            }
            stopKeys(mc);
            lookAtPoint(player, center);
            Direction face = Direction.getNearest(
                    (int) Math.round((player.getX() - center.x) * 1000.0D),
                    (int) Math.round((player.getEyeY() - center.y) * 1000.0D),
                    (int) Math.round((player.getZ() - center.z) * 1000.0D),
                    Direction.UP);
            mc.gameMode.startDestroyBlock(targetBlock, face);
            miningFace = face;
            miningStarted = true;
            miningTicks = 0;
            if (XiaoqiClient.follower() != null) {
                XiaoqiClient.follower().setWork(XiaoqiEntity.WORK_MINE, 80);
            }
            return;
        }
        // 挖掘中
        miningTicks++;
        lookAtPoint(player, center);
        boolean broken = mc.level.getBlockState(targetBlock).isAir();
        if (!broken) {
            mc.gameMode.continueDestroyBlock(targetBlock, miningFace);
        }
        if (broken || miningTicks > 160) {
            if (!broken) {
                mc.gameMode.stopDestroyBlock();
            }
            if (broken) {
                done++;
                pickupPos = targetBlock;
                pickupTicks = 14;
            }
            targetBlock = null;
            miningStarted = false;
            if (XiaoqiClient.follower() != null) {
                XiaoqiClient.follower().clearWork();
            }
            if (done >= wanted) {
                finish("收集好了，一共 " + done + " 份" + collectLabel(targetKind) + "。");
            }
        }
    }

    private static String collectLabel(String kind) {
        return switch (kind) {
            case "log" -> "木头";
            case "stone" -> "石头";
            case "coal_ore" -> "煤矿";
            case "iron_ore" -> "铁矿";
            case "diamond_ore" -> "钻石矿";
            case "dirt" -> "泥土";
            case "sand" -> "沙子";
            default -> kind;
        };
    }

    private static boolean matchesBlock(BlockState state, String kind) {
        return switch (kind) {
            case "log" -> state.is(BlockTags.LOGS);
            case "stone" -> state.is(BlockTags.BASE_STONE_OVERWORLD)
                    || state.is(Blocks.COBBLESTONE) || state.is(Blocks.COBBLED_DEEPSLATE)
                    || state.is(Blocks.STONE) || state.is(Blocks.DEEPSLATE);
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

    private static BlockPos findNearestBlock(net.minecraft.world.level.Level level, LocalPlayer player,
                                             String kind, int radius) {
        BlockPos origin = player.blockPosition();
        BlockPos best = null;
        double bestDist = Double.MAX_VALUE;
        for (int dx = -radius; dx <= radius; dx++) {
            for (int dy = -6; dy <= 6; dy++) {
                for (int dz = -radius; dz <= radius; dz++) {
                    BlockPos pos = origin.offset(dx, dy, dz);
                    BlockState state = level.getBlockState(pos);
                    if (state.isAir() || !matchesBlock(state, kind)) {
                        continue;
                    }
                    if (state.getDestroySpeed(level, pos) < 0.0F) {
                        continue; // 基岩之类不可破坏
                    }
                    double dist = player.distanceToSqr(pos.getX() + 0.5, pos.getY() + 0.5, pos.getZ() + 0.5);
                    if (dist < bestDist) {
                        bestDist = dist;
                        best = pos;
                    }
                }
            }
        }
        return best == null ? null : best.immutable();
    }

    /* ── 打怪 ─────────────────────────────────────────────────── */

    private static void beginFight() {
        resetTask();
        task = Task.FIGHT;
        taskTicks = 0;
        targetEntityId = -1;
        XiaoqiClient.say("好，我去打怪。");
    }

    private static LivingEntity findNearestHostile(net.minecraft.world.level.Level level, LocalPlayer player,
                                                   double radius) {
        AABB box = player.getBoundingBox().inflate(radius);
        List<Monster> mobs = level.getEntitiesOfClass(Monster.class, box, LivingEntity::isAlive);
        return mobs.stream()
                .min(Comparator.comparingDouble(player::distanceToSqr))
                .orElse(null);
    }

    private static LivingEntity resolveEntity(net.minecraft.world.level.Level level, int id) {
        var entity = level.getEntity(id);
        return entity instanceof LivingEntity living && living.isAlive() ? living : null;
    }

    private static void tickFight(Minecraft mc, LocalPlayer player) {
        if (mc.level == null || mc.gameMode == null) {
            resetTask();
            return;
        }
        LivingEntity target = targetEntityId >= 0 ? resolveEntity(mc.level, targetEntityId) : null;
        if (target == null || player.distanceTo(target) > 28.0D) {
            target = findNearestHostile(mc.level, player, 16.0D);
            if (target == null) {
                if (taskTicks > 10) {
                    finish("附近没有看到怪物。");
                }
                return;
            }
            targetEntityId = target.getId();
        }
        if (player.getHealth() <= 5.0F) {
            finish("我血不多了，先撤！");
            return;
        }
        double dist = player.distanceTo(target);
        if (dist > 2.9D) {
            walkToward(mc, player, target.position(), 2.3D);
            if (stuckTicks > 10) {
                stuckTicks = 0;
            }
            return;
        }
        stopKeys(mc);
        lookAtPoint(player, new Vec3(target.getX(), target.getEyeY() - 0.25D, target.getZ()));
        if (XiaoqiClient.follower() != null) {
            XiaoqiClient.follower().setWork(XiaoqiEntity.WORK_ATTACK, 8);
        }
        if (player.getAttackStrengthScale(0.5F) >= 0.9F) {
            mc.gameMode.attack(player, target);
            player.swing(InteractionHand.MAIN_HAND);
        }
    }

    /* ── 合成（1.21.4：配方书 RecipeDisplayId） ─────────────────── */

    private static void beginCraft(String itemId, int count) {
        if (itemId == null || itemId.isBlank()) {
            finish("要做的东西没听清，告诉我物品名，比如「做一把石镐」。");
            return;
        }
        resetTask();
        task = Task.CRAFT;
        targetKind = itemId.trim();
        wanted = Math.max(1, count);
        done = 0;
        taskTicks = 0;
        craftPhase = 0;
        craftWait = 0;
        XiaoqiClient.say("好，我来做" + labelOfItem(targetKind) + "。");
    }

    private static Item resolveItem(String itemId) {
        if (itemId == null) {
            return null;
        }
        ResourceLocation id = ResourceLocation.tryParse(itemId);
        if (id == null || !BuiltInRegistries.ITEM.containsKey(id)) {
            return null;
        }
        return BuiltInRegistries.ITEM.get(id).map(Holder.Reference::value).orElse(null);
    }

    private static String labelOfItem(String itemId) {
        Item item = resolveItem(itemId);
        if (item == null) {
            return itemId;
        }
        try {
            return new ItemStack(item).getHoverName().getString();
        } catch (RuntimeException e) {
            return itemId;
        }
    }

    /** 从客户端配方书（服务器同步的配方展示）里找 2×2 可合成的目标物品。 */
    private static RecipeDisplayId findCraftDisplay(LocalPlayer player, Item item) {
        for (var collection : player.getRecipeBook().getCollections()) {
            for (RecipeDisplayEntry entry : collection.getRecipes()) {
                RecipeDisplay display = entry.display();
                SlotDisplay result;
                if (display instanceof ShapedCraftingRecipeDisplay shaped) {
                    if (shaped.width() > 2 || shaped.height() > 2) {
                        continue;
                    }
                    result = shaped.result();
                } else if (display instanceof ShapelessCraftingRecipeDisplay shapeless) {
                    if (shapeless.ingredients().size() > 4) {
                        continue;
                    }
                    result = shapeless.result();
                } else {
                    continue;
                }
                if (result instanceof SlotDisplay.ItemSlotDisplay itemSlot
                        && itemSlot.item().value() == item) {
                    return entry.id();
                }
            }
        }
        return null;
    }

    private static void tickCraft(Minecraft mc, LocalPlayer player) {
        if (mc.gameMode == null) {
            resetTask();
            return;
        }
        Item item = resolveItem(targetKind);
        if (item == null) {
            finish("我不认识这个物品：" + targetKind + "。");
            return;
        }
        RecipeDisplayId displayId = findCraftDisplay(player, item);
        if (displayId == null) {
            finish("没找到 " + labelOfItem(targetKind) + " 的 2×2 合成配方（3×3 配方要在工作台做）。");
            return;
        }
        if (craftWait > 0) {
            craftWait--;
            return;
        }
        switch (craftPhase) {
            case 0 -> {
                mc.gameMode.handlePlaceRecipe(player.inventoryMenu.containerId, displayId, false);
                craftPhase = 1;
                craftWait = 5;
            }
            case 1 -> {
                ItemStack result = player.inventoryMenu.getSlot(InventoryMenu.RESULT_SLOT).getItem();
                if (result.isEmpty()) {
                    finish("材料不够，做不了 " + labelOfItem(targetKind) + "。");
                    return;
                }
                mc.gameMode.handleInventoryMouseClick(player.inventoryMenu.containerId,
                        InventoryMenu.RESULT_SLOT, 0, ClickType.QUICK_MOVE, player);
                done++;
                craftPhase = 2;
                craftWait = 4;
            }
            default -> {
                if (done >= wanted) {
                    finish("做好了：" + labelOfItem(targetKind) + " x" + done + "。");
                    return;
                }
                craftPhase = 0;
            }
        }
    }

    /* ── 自主游玩 ─────────────────────────────────────────────── */

    private static void tickAuto(Minecraft mc, LocalPlayer player) {
        if (autoCooldown > 0) {
            autoCooldown--;
            return;
        }
        if (player.getHealth() <= 6.0F) {
            finish("我血不多了，先停手，你注意安全。");
            return;
        }
        LivingEntity mob = findNearestHostile(mc.level, player, 10.0D);
        if (mob != null) {
            task = Task.FIGHT;
            taskTicks = 0;
            targetEntityId = mob.getId();
            return;
        }
        BlockPos log = findNearestBlock(mc.level, player, "log", 10);
        if (log != null) {
            task = Task.COLLECT;
            targetKind = "log";
            wanted = 2;
            done = 0;
            taskTicks = 0;
            targetBlock = null;
            miningStarted = false;
            return;
        }
        BlockPos stone = findNearestBlock(mc.level, player, "stone", 10);
        if (stone != null) {
            task = Task.COLLECT;
            targetKind = "stone";
            wanted = 2;
            done = 0;
            taskTicks = 0;
            targetBlock = null;
            miningStarted = false;
            return;
        }
        // 有原木/木板就做点基础工具（木棍 / 工作台）
        if (countItem(player, "minecraft:stick") < 8 && countItem(player, "minecraft:oak_planks") >= 2) {
            startAutoCraft("minecraft:stick", 4);
            return;
        }
        if (countItem(player, "minecraft:crafting_table") < 1 && countItem(player, "minecraft:oak_planks") >= 4) {
            startAutoCraft("minecraft:crafting_table", 1);
            return;
        }
        autoCooldown = 40;
    }

    private static void startAutoCraft(String itemId, int count) {
        task = Task.CRAFT;
        targetKind = itemId;
        wanted = count;
        done = 0;
        taskTicks = 0;
        craftPhase = 0;
        craftWait = 0;
    }

    private static int countItem(LocalPlayer player, String itemId) {
        Item item = resolveItem(itemId);
        if (item == null) {
            return 0;
        }
        int total = 0;
        for (int i = 0; i < player.getInventory().getContainerSize(); i++) {
            ItemStack stack = player.getInventory().getItem(i);
            if (!stack.isEmpty() && stack.is(item)) {
                total += stack.getCount();
            }
        }
        return total;
    }

    private static int countLogs(LocalPlayer player) {
        int total = 0;
        for (int i = 0; i < player.getInventory().getContainerSize(); i++) {
            ItemStack stack = player.getInventory().getItem(i);
            if (!stack.isEmpty() && stack.is(ItemTags.LOGS)) {
                total += stack.getCount();
            }
        }
        return total;
    }

    /* ── 移动 / 视角 / 结束 ───────────────────────────────────── */

    private static void stopKeys(Minecraft mc) {
        if (mc.options == null) {
            return;
        }
        mc.options.keyUp.setDown(false);
        mc.options.keyDown.setDown(false);
        mc.options.keyLeft.setDown(false);
        mc.options.keyRight.setDown(false);
        mc.options.keyJump.setDown(false);
        mc.options.keySprint.setDown(false);
        jumpTicks = 0;
    }

    private static void lookAtPoint(LocalPlayer player, Vec3 target) {
        Vec3 eye = player.getEyePosition();
        double dx = target.x - eye.x;
        double dy = target.y - eye.y;
        double dz = target.z - eye.z;
        double horizontal = Math.sqrt(dx * dx + dz * dz);
        player.setYRot((float) (Math.toDegrees(Math.atan2(dz, dx))) - 90.0F);
        player.setXRot((float) (-Math.toDegrees(Math.atan2(dy, horizontal))));
    }

    /** 朝目标水平移动；到达（水平距离 ≤ stopDistance 且高度差合理）返回 true。 */
    private static boolean walkToward(Minecraft mc, LocalPlayer player, Vec3 target, double stopDistance) {
        Vec3 pos = player.position();
        double dx = target.x - pos.x;
        double dz = target.z - pos.z;
        double horizontal = Math.sqrt(dx * dx + dz * dz);
        if (horizontal <= stopDistance && target.y - pos.y <= 3.0D && pos.y - target.y <= 2.5D) {
            stopKeys(mc);
            return true;
        }
        player.setYRot((float) (Math.toDegrees(Math.atan2(dz, dx))) - 90.0F);
        player.setXRot(0.0F);
        mc.options.keyUp.setDown(true);
        if (jumpTicks > 0) {
            mc.options.keyJump.setDown(true);
            jumpTicks--;
            if (jumpTicks == 0) {
                mc.options.keyJump.setDown(false);
            }
        }
        moveCheckTicks++;
        if (moveCheckTicks >= 15) {
            if (stuckCheckPos != null && pos.distanceToSqr(stuckCheckPos) < 0.04D) {
                stuckTicks++;
                jumpTicks = 12;
                mc.options.keyJump.setDown(true);
            } else {
                stuckTicks = 0;
            }
            stuckCheckPos = pos;
            moveCheckTicks = 0;
        }
        return false;
    }

    private static void finish(String message) {
        if (message != null && !message.isEmpty()) {
            XiaoqiClient.say(message);
        }
        resetTask();
    }

    private static void resetTask() {
        Minecraft mc = Minecraft.getInstance();
        if (mc != null) {
            stopKeys(mc);
            if (mc.gameMode != null && miningStarted) {
                mc.gameMode.stopDestroyBlock();
            }
        }
        task = Task.NONE;
        targetBlock = null;
        pickupPos = null;
        pickupTicks = 0;
        miningStarted = false;
        miningTicks = 0;
        targetEntityId = -1;
        craftPhase = 0;
        craftWait = 0;
        stuckTicks = 0;
        stuckCheckPos = null;
        moveCheckTicks = 0;
        if (XiaoqiClient.follower() != null) {
            XiaoqiClient.follower().clearWork();
        }
        if (autoMode) {
            autoCooldown = 40;
        }
    }
}
