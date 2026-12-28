package me.aurora.companion.forge;

import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import com.google.gson.JsonParser;

import net.minecraft.network.FriendlyByteBuf;
import net.minecraft.resources.ResourceLocation;
import net.minecraft.server.level.ServerPlayer;
import net.minecraftforge.network.NetworkDirection;
import net.minecraftforge.network.NetworkRegistry;
import net.minecraftforge.network.simple.SimpleChannel;

/**
 * 客户端 → 服务端的动作通道：把启动器解析出的动作（collect / explore / pickup / come …）
 * 交给集成服务端上的小七实体执行。
 */
public final class CompanionNetwork {
    private static final String PROTOCOL = "1";
    public static final SimpleChannel CHANNEL = NetworkRegistry.newSimpleChannel(
            new ResourceLocation(AuroraCompanionMod.MOD_ID, "actions"),
            () -> PROTOCOL,
            PROTOCOL::equals,
            PROTOCOL::equals);

    private static boolean registered = false;

    private CompanionNetwork() {
    }

    public static void register() {
        if (registered) {
            return;
        }
        registered = true;
        CHANNEL.messageBuilder(ActionMessage.class, 0, NetworkDirection.PLAY_TO_SERVER)
                .encoder(ActionMessage::encode)
                .decoder(ActionMessage::decode)
                .consumerMainThread((message, context) -> {
                    ServerPlayer sender = context.get().getSender();
                    if (sender != null) {
                        CompanionServer.handleAction(sender, message.action, message.target, message.count, message.params());
                    }
                })
                .add();
    }

    /** 客户端调用：把动作发给服务端。只在单人（集成服务端装有本模组）时调用。 */
    public static void sendAction(String action, String target, int count, String paramsJson) {
        CHANNEL.sendToServer(new ActionMessage(
                action == null ? "" : action,
                target == null ? "" : target,
                count,
                paramsJson == null ? "" : paramsJson));
    }

    public static final class ActionMessage {
        final String action;
        final String target;
        final int count;
        final String paramsJson;

        ActionMessage(String action, String target, int count, String paramsJson) {
            this.action = action;
            this.target = target;
            this.count = count;
            this.paramsJson = paramsJson == null ? "" : paramsJson;
        }

        /** 结构化参数；解析失败（旧版客户端 / 空串）时返回 null，实体会回退到 target / count。 */
        JsonObject params() {
            if (paramsJson.isBlank()) {
                return null;
            }
            try {
                JsonElement parsed = JsonParser.parseString(paramsJson);
                return parsed != null && parsed.isJsonObject() ? parsed.getAsJsonObject() : null;
            } catch (RuntimeException e) {
                return null;
            }
        }

        void encode(FriendlyByteBuf buffer) {
            buffer.writeUtf(action, 64);
            buffer.writeUtf(target, 128);
            buffer.writeVarInt(count);
            buffer.writeUtf(paramsJson.length() > 2048 ? paramsJson.substring(0, 2048) : paramsJson, 2048);
        }

        static ActionMessage decode(FriendlyByteBuf buffer) {
            String action = buffer.readUtf(64);
            String target = buffer.readUtf(128);
            int count = buffer.readVarInt();
            String params = buffer.readableBytes() > 0 ? buffer.readUtf(2048) : "";
            return new ActionMessage(action, target, count, params);
        }
    }
}