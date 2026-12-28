package me.aurora.companion.forge;

import com.google.gson.Gson;
import com.google.gson.JsonObject;
import net.minecraft.client.Minecraft;
import net.minecraft.core.BlockPos;
import net.minecraft.network.chat.Component;
import net.minecraft.world.phys.Vec3;
import net.minecraftforge.client.event.ClientChatEvent;
import net.minecraftforge.client.event.ClientChatReceivedEvent;
import net.minecraftforge.client.event.ClientPlayerNetworkEvent;
import net.minecraftforge.common.MinecraftForge;
import net.minecraftforge.event.TickEvent;
import net.minecraftforge.eventbus.api.EventPriority;
import net.minecraftforge.eventbus.api.SubscribeEvent;
import org.slf4j.Logger;
import org.slf4j.LoggerFactory;

import java.net.URI;
import java.net.http.HttpClient;
import java.net.http.HttpRequest;
import java.net.http.HttpResponse;
import java.time.Duration;
import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.CompletableFuture;

/**
 * Aurora Companion 客户端主体：负责观察上报、聊天（#ai 前缀）与把启动器解析出的
 * 动作转发给服务端的小七实体（单人世界）。玩家角色本身完全由玩家控制，模组不会再
 * 代替玩家移动、挖掘、攻击或操作背包。
 *
 * <p>多人服务器（服务端没有本模组）时退化为本地幽灵实体，只会跟随 / 待命 / 探索。</p>
 */
public final class ClientCompanion {
    static final Gson GSON = new Gson();
    static final Logger LOGGER = LoggerFactory.getLogger("aurora-companion");
    private static final String PREFIX = "#ai";
    /** 多人回退幽灵实体的固定实体 id（仅客户端，避免与真实实体冲突）。 */
    private static final int GHOST_ENTITY_ID = 95270001;
    private static final int OBSERVE_FLUSH_TICKS = 400;
    private static final int MAX_BUFFER = 40;

    private static String port = "";
    private static String token = "";
    private static String playerName = "Player";
    private static boolean active = false;
    private static boolean inWorld = false;
    private static boolean awaitingReply = false;
    private static int tickCounter = 0;
    private static int lastHealth = -1;
    private static String lastDimension = "";
    private static int lookTicks = 0;
    private static final ArrayDeque<String> eventBuffer = new ArrayDeque<>();
    /** 仅多人回退时使用的客户端幽灵实体。 */
    private static XiaoqiEntity ghost;
    private static Vec3 ghostWanderTarget;
    private static int ghostWanderCooldown = 0;

    private static final HttpClient HTTP = HttpClient.newBuilder()
            .connectTimeout(Duration.ofSeconds(5))
            .build();

    private ClientCompanion() {
    }

    /** 仅客户端（{@code FMLEnvironment.dist.isClient()}）时调用一次。 */
    public static void init() {
        port = System.getProperty("aurora.ai.port", "");
        token = System.getProperty("aurora.ai.token", "");
        playerName = System.getProperty("aurora.ai.player", "Player");
        active = !port.isEmpty() && !token.isEmpty();
        if (!active) {
            LOGGER.info("Aurora AI 未由启动器注入（-Daurora.ai.port/token 缺失），伙伴保持沉默");
            return;
        }

        MinecraftForge.EVENT_BUS.register(new Object() {
            @SubscribeEvent(priority = EventPriority.HIGHEST)
            public void onClientChat(ClientChatEvent event) {
                String message = event.getMessage();
                // 拦截 #ai 私聊伙伴；普通聊天作为观察素材
                if (inWorld && message.startsWith(PREFIX)) {
                    String question = message.substring(PREFIX.length()).trim();
                    if (!question.isEmpty()) {
                        ask(question);
                    }
                    event.setCanceled(true);
                    return;
                }
                record("聊天", message);
            }

            @SubscribeEvent
            public void onChatReceived(ClientChatReceivedEvent event) {
                if (inWorld) {
                    String text = event.getMessage().getString();
                    if (text.length() > 120) {
                        text = text.substring(0, 120);
                    }
                    record("系统消息", text);
                }
            }

            @SubscribeEvent
            public void onLoggingIn(ClientPlayerNetworkEvent.LoggingIn event) {
                inWorld = true;
                tickCounter = 0;
                JsonObject body = new JsonObject();
                body.addProperty("player", playerName);
                body.addProperty("singleplayer", Minecraft.getInstance().isSingleplayer());
                post("/hello", body).thenAccept(reply -> {
                    String greeting = stringField(reply, "greeting");
                    if (!greeting.isEmpty()) {
                        runOnClient(() -> say(greeting));
                    }
                });
            }

            @SubscribeEvent
            public void onLoggingOut(ClientPlayerNetworkEvent.LoggingOut event) {
                inWorld = false;
                lookTicks = 0;
                removeGhost();
            CompanionResults.clear();
                lastHealth = -1;
                lastDimension = "";
                synchronized (eventBuffer) {
                    eventBuffer.clear();
                }
            }

            @SubscribeEvent
            public void onClientTick(TickEvent.ClientTickEvent event) {
                if (event.phase != TickEvent.Phase.END) {
                    return;
                }
                onTick();
            }
        });

        LOGGER.info("Aurora Companion active: 127.0.0.1:{} player={}", port, playerName);
    }

    private static void onTick() {
        Minecraft client = Minecraft.getInstance();
        if (!inWorld || client.player == null || client.level == null) {
            return;
        }
        tickCounter++;

        // 生命值骤降 / 死亡
        int health = (int) Math.ceil(client.player.getHealth());
        if (health != lastHealth) {
            if (health == 0 && lastHealth > 0) {
                record("死亡", "在 " + describePosition(client) + " 倒下了");
            } else if (lastHealth > 0 && health < lastHealth - 4) {
                record("受伤", "生命值 " + lastHealth + " → " + health);
            }
            lastHealth = health;
        }

        // 维度切换
        String dimension = client.level.dimension().location().toString();
        if (!dimension.equals(lastDimension)) {
            if (!lastDimension.isEmpty()) {
                record("维度切换", lastDimension + " → " + dimension);
            }
            lastDimension = dimension;
        }

        if (lookTicks > 0) {
            lookTicks--;
        }
        // 单人世界由服务端真实实体自己活动；只有多人服务器才使用本地幽灵回退。
        if (!client.isSingleplayer()) {
            tickGhost(client);
        }

        if (tickCounter % OBSERVE_FLUSH_TICKS == 0 && !eventBuffer.isEmpty()) {
            flushObservations(client);
        }
        if (tickCounter % 60 == 0) {
            flushResults();
        }
    }

    /* ── 多人服务器回退：只跟随 / 待命 / 探索的客户端幽灵 ─────── */

    private static void tickGhost(Minecraft client) {
        if (client.player == null || client.level == null) {
            return;
        }
        if (ghost == null || ghost.isRemoved() || ghost.level() != client.level) {
            ghost = AuroraCompanionMod.XIAOQI.get().create(client.level);
            if (ghost != null) {
                ghost.markGhost();
                ghost.setId(GHOST_ENTITY_ID);
                ghost.setPos(client.player.position());
                ghost.setMode(XiaoqiEntity.Mode.FOLLOW);
                client.level.putNonPlayerEntity(GHOST_ENTITY_ID, ghost);
            }
            return;
        }
        Vec3 playerPos = client.player.position();
        double distPlayer = ghost.position().distanceTo(playerPos);
        switch (ghost.mode()) {
            case FOLLOW -> {
                if (distPlayer > 20.0D) {
                    ghost.setPos(playerPos.x, playerPos.y, playerPos.z);
                    ghost.setAnchor(playerPos);
                } else {
                    double yaw = Math.toRadians(client.player.getYRot());
                    Vec3 back = new Vec3(-Math.sin(yaw), 0, Math.cos(yaw)).scale(-2.2);
                    Vec3 side = new Vec3(Math.cos(yaw), 0, Math.sin(yaw)).scale(0.9);
                    ghost.setAnchor(playerPos.add(back).add(side));
                }
            }
            case EXPLORE -> tickGhostExplore(client, ghost, playerPos, distPlayer);
            default -> ghost.setAnchor(ghost.position());
        }
        ghost.setLookingAtPlayer(lookTicks > 0);
        ghost.clientTick();
    }

    private static void tickGhostExplore(Minecraft client, XiaoqiEntity entity, Vec3 playerPos, double distPlayer) {
        if (distPlayer > 22.0D) {
            entity.setPos(playerPos.x, playerPos.y, playerPos.z);
            entity.setAnchor(playerPos);
            ghostWanderTarget = null;
            ghostWanderCooldown = 20;
            return;
        }
        if (ghostWanderTarget == null || entity.position().distanceTo(ghostWanderTarget) < 0.8D) {
            if (ghostWanderCooldown > 0) {
                ghostWanderCooldown--;
                entity.setAnchor(entity.position());
                return;
            }
            double angle = client.level.random.nextDouble() * Math.PI * 2.0D;
            double radius = 4.0D + client.level.random.nextDouble() * 8.0D;
            ghostWanderTarget = new Vec3(
                    playerPos.x + Math.cos(angle) * radius,
                    playerPos.y,
                    playerPos.z + Math.sin(angle) * radius);
        }
        entity.setAnchor(ghostWanderTarget);
        if (entity.position().distanceTo(ghostWanderTarget) < 0.8D) {
            ghostWanderTarget = null;
            ghostWanderCooldown = 30 + client.level.random.nextInt(40);
        }
    }

    private static void removeGhost() {
        if (ghost != null) {
            ghost.discard();
            ghost = null;
        }
        ghostWanderTarget = null;
        ghostWanderCooldown = 0;
    }

    /* ── 动作分发：单人交给服务端小七实体，多人只操作本地幽灵 ─── */

    /** 伙伴现状：单人读服务端实体上报的快照，多人只有幽灵模式的说明。 */
    private static String companionState() {
        Minecraft client = Minecraft.getInstance();
        if (client == null) {
            return "小七还没连上世界";
        }
        if (client.isSingleplayer()) {
            String state = CompanionResults.state();
            return state.isEmpty() ? "小七还没生成（刚进世界），状态未知" : state;
        }
        return "在多人服务器里，小七只能跟随、待命、探索、看你、说话；动手的活儿要单人世界。";
    }

    private static void dispatchAction(String action, String target, int count, JsonObject params) {
        Minecraft client = Minecraft.getInstance();
        if (client == null || client.player == null) {
            return;
        }
        if (client.isSingleplayer()) {
            try {
                CompanionNetwork.sendAction(action, target, count, params == null ? "" : GSON.toJson(params));
            } catch (Throwable error) {
                LOGGER.warn("Aurora Companion 动作发送失败", error);
                say("（小七的动作没能送达服务端）");
            }
            return;
        }
        handleGhostAction(action, target, count, params);
    }

    private static void handleGhostAction(String action, String target, int count, JsonObject params) {
        String act = action == null ? "" : action.trim().toLowerCase();
        Minecraft client = Minecraft.getInstance();
        switch (act) {
            case "follow" -> {
                if (ghost != null) {
                    ghost.setMode(XiaoqiEntity.Mode.FOLLOW);
                }
                ghostWanderTarget = null;
            }
            case "stop" -> {
                if (ghost != null) {
                    ghost.setMode(XiaoqiEntity.Mode.STOP);
                }
                ghostWanderTarget = null;
            }
            case "come" -> {
                if (ghost != null && client.player != null) {
                    Vec3 pos = client.player.position();
                    ghost.setPos(pos.x, pos.y, pos.z);
                    ghost.setAnchor(pos);
                    ghost.setMode(XiaoqiEntity.Mode.FOLLOW);
                }
                ghostWanderTarget = null;
            }
            case "look" -> {
                int seconds = intParam(params, "seconds", count > 0 ? count : 5);
                lookTicks = Math.max(lookTicks, Math.max(1, Math.min(60, seconds)) * 20);
            }
            case "say" -> {
                String text = stringField(params, "message");
                say(text.isEmpty() && target != null ? target : text);
            }
            case "explore", "auto" -> {
                if (ghost != null) {
                    ghost.setMode(XiaoqiEntity.Mode.EXPLORE);
                }
                ghostWanderTarget = null;
                ghostWanderCooldown = 10;
            }
            default -> say("（多人服务器里小七只能跟随、探索和陪你聊天，收集物品需要单人世界哦）");
        }
    }

    private static String describePosition(Minecraft client) {
        if (client.player == null || client.level == null) {
            return "未知位置";
        }
        BlockPos pos = client.player.blockPosition();
        return client.level.dimension().location() + " (" + pos.getX() + ", " + pos.getY() + ", " + pos.getZ() + ")";
    }

    private static void record(String type, String detail) {
        if (!active || detail == null || detail.isBlank()) {
            return;
        }
        synchronized (eventBuffer) {
            if (eventBuffer.size() >= MAX_BUFFER) {
                eventBuffer.poll();
            }
            eventBuffer.add(type + "|" + detail);
        }
    }

    private static void flushObservations(Minecraft client) {
        List<String> events;
        synchronized (eventBuffer) {
            if (eventBuffer.isEmpty()) {
                return;
            }
            events = new ArrayList<>(eventBuffer);
            eventBuffer.clear();
        }
        JsonObject body = new JsonObject();
        body.addProperty("player", playerName);
        body.addProperty("position", describePosition(client));
        body.addProperty("health", (int) Math.ceil(client.player.getHealth()));
        body.addProperty("state", companionState());
        StringBuilder array = new StringBuilder("[");
        for (int index = 0; index < events.size(); index++) {
            String[] split = events.get(index).split("\\|", 2);
            array.append("{\"type\":\"").append(escape(split[0]))
                    .append("\",\"detail\":\"").append(escape(split.length > 1 ? split[1] : ""))
                    .append("\"}");
            if (index < events.size() - 1) {
                array.append(",");
            }
        }
        array.append("]");
        body.addProperty("eventsJson", array.toString());
        post("/observe", body).thenAccept(reply -> {
            String remark = stringField(reply, "remark");
            if (remark != null && !remark.isEmpty()) {
                runOnClient(() -> say(remark));
            }
        });
    }

    /** 把小七这一段的执行结果送回启动器，让伙伴下一轮知道自己到底做成没有。 */
    private static void flushResults() {
        if (!active) {
            return;
        }
        List<String> results = CompanionResults.drain();
        if (results.isEmpty()) {
            return;
        }
        JsonObject body = new JsonObject();
        body.addProperty("player", playerName);
        body.addProperty("result", String.join("；", results));
        post("/result", body);
    }

    private static void ask(String question) {
        if (awaitingReply) {
            say("（小七还在想上一句话，稍等…）");
            return;
        }
        awaitingReply = true;
        say("（小七正在思考…）");
        JsonObject body = new JsonObject();
        body.addProperty("player", playerName);
        body.addProperty("message", question);
        body.addProperty("state", companionState());
        post("/chat", body).thenAccept(reply -> {
            String answer = stringField(reply, "reply");
            String action = stringField(reply, "action");
            String target = stringField(reply, "target");
            int count = intField(reply, "count");
            JsonObject params = objectField(reply, "params");
            runOnClient(() -> {
                say(answer.isEmpty() ? "（小七走神了，再问一次试试）" : answer);
                awaitingReply = false;
                if (!action.isEmpty() && !"none".equalsIgnoreCase(action)) {
                    dispatchAction(action, target, count, params);
                }
            });
        }).exceptionally(error -> {
            runOnClient(() -> {
                say("（小七暂时联系不上思绪：检查启动器 AI 设置）");
                awaitingReply = false;
            });
            return null;
        });
    }

    private static CompletableFuture<JsonObject> post(String path, JsonObject body) {
        HttpRequest request;
        try {
            request = HttpRequest.newBuilder()
                    .uri(URI.create("http://127.0.0.1:" + port + path))
                    .timeout(Duration.ofSeconds(30))
                    .header("Authorization", "Bearer " + token)
                    .header("Content-Type", "application/json")
                    .POST(HttpRequest.BodyPublishers.ofString(GSON.toJson(body)))
                    .build();
        } catch (Exception error) {
            return CompletableFuture.failedFuture(error);
        }
        return HTTP.sendAsync(request, HttpResponse.BodyHandlers.ofString())
                .thenApply(response -> {
                    JsonObject parsed = GSON.fromJson(response.body(), JsonObject.class);
                    return parsed == null ? new JsonObject() : parsed;
                })
                .exceptionally(error -> {
                    LOGGER.warn("Aurora AI request failed", error);
                    return new JsonObject();
                });
    }

    private static void runOnClient(Runnable task) {
        Minecraft client = Minecraft.getInstance();
        if (client != null) {
            client.execute(task);
        }
    }

    static void say(String message) {
        Minecraft client = Minecraft.getInstance();
        if (client != null && client.gui != null) {
            client.gui.getChat().addMessage(Component.literal("§d[小七] §f" + message));
        }
    }

    private static JsonObject objectField(JsonObject object, String field) {
        if (object == null || !object.has(field) || !object.get(field).isJsonObject()) {
            return null;
        }
        return object.getAsJsonObject(field);
    }

    private static int intParam(JsonObject params, String key, int fallback) {
        if (params == null || !params.has(key) || params.get(key).isJsonNull()) {
            return fallback;
        }
        try {
            return (int) Math.floor(Double.parseDouble(params.get(key).getAsString().trim()));
        } catch (RuntimeException e) {
            return fallback;
        }
    }

    private static String stringField(JsonObject object, String field) {
        if (object == null || !object.has(field) || object.get(field).isJsonNull()) {
            return "";
        }
        try {
            return object.get(field).getAsString();
        } catch (RuntimeException e) {
            return "";
        }
    }

    private static int intField(JsonObject object, String field) {
        if (object == null || !object.has(field) || object.get(field).isJsonNull()) {
            return 0;
        }
        try {
            return object.get(field).getAsInt();
        } catch (RuntimeException e) {
            return 0;
        }
    }

    private static String escape(String value) {
        return value.replace("\\", "\\\\").replace("\"", "\\\"");
    }
}