package me.aurora.companion.forge;

import net.minecraftforge.api.distmarker.Dist;
import net.minecraftforge.client.event.EntityRenderersEvent;
import net.minecraftforge.eventbus.api.SubscribeEvent;
import net.minecraftforge.fml.common.Mod;

/** 客户端渲染器注册（单独类文件，避免嵌套类被注解扫描漏掉）。 */
@Mod.EventBusSubscriber(modid = AuroraCompanionMod.MOD_ID, bus = Mod.EventBusSubscriber.Bus.MOD, value = Dist.CLIENT)
public final class ClientSetup {
    private ClientSetup() {
    }

    @SubscribeEvent
    public static void onRegisterRenderers(EntityRenderersEvent.RegisterRenderers event) {
        event.registerEntityRenderer(AuroraCompanionMod.XIAOQI.get(), XiaoqiGeoRenderer::new);
    }
}
