package me.aurora.companion.forge;

import net.minecraft.world.entity.EntityType;
import net.minecraft.world.entity.MobCategory;
import net.minecraftforge.api.distmarker.Dist;
import net.minecraftforge.event.entity.EntityAttributeCreationEvent;
import net.minecraftforge.fml.common.Mod;
import net.minecraftforge.fml.javafmlmod.FMLJavaModLoadingContext;
import net.minecraftforge.fml.loading.FMLEnvironment;
import net.minecraftforge.registries.DeferredRegister;
import net.minecraftforge.registries.ForgeRegistries;
import net.minecraftforge.registries.RegistryObject;

/**
 * Aurora Companion「小七」——Forge 1.20.1 入口。
 *
 * <p>小七是注册在服务端的独立实体（银铃 · GLM 狐娘 GeckoLib 模型）：会自己走路、跟随、
 * 探索、挖掘 / 拾取并把物品交给玩家；所有动作都不再操控玩家角色。客户端只负责聊天、
 * 观察上报与把动作指令发给服务端（{@link CompanionNetwork}）。</p>
 */
@Mod(AuroraCompanionMod.MOD_ID)
public class AuroraCompanionMod {
    public static final String MOD_ID = "aurora_companion";

    public static final DeferredRegister<EntityType<?>> ENTITY_TYPES =
            DeferredRegister.create(ForgeRegistries.ENTITY_TYPES, MOD_ID);

    public static final RegistryObject<EntityType<XiaoqiEntity>> XIAOQI = ENTITY_TYPES.register("xiaoqi",
            () -> EntityType.Builder.<XiaoqiEntity>of(XiaoqiEntity::new, MobCategory.MISC)
                    .sized(0.6F, 1.85F)
                    .clientTrackingRange(10)
                    .build(MOD_ID + ":xiaoqi"));

    public AuroraCompanionMod() {
        ENTITY_TYPES.register(FMLJavaModLoadingContext.get().getModEventBus());
        FMLJavaModLoadingContext.get().getModEventBus().addListener(AuroraCompanionMod::onAttributes);
        CompanionNetwork.register();
        if (FMLEnvironment.dist.isClient()) {
            ClientCompanion.init();
        }
    }

    private static void onAttributes(EntityAttributeCreationEvent event) {
        event.put(XIAOQI.get(), XiaoqiEntity.createAttributes().build());
    }
}