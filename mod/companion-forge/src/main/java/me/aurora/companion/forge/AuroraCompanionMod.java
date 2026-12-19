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
 * Aurora Companion「小七」——Forge 1.20.1 客户端入口。
 *
 * <p>小七的外观是银铃（GLM 狐娘）GeckoLib 模型；除了聊天陪伴，还能按玩家指令
 * 自动收集材料、打怪、合成，或进入自主游玩模式（见 {@link CompanionBot}）。
 * 所有操作都走玩家自己的客户端输入/发包，不修改服务端规则。</p>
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
        if (FMLEnvironment.dist.isClient()) {
            ClientCompanion.init();
        }
    }

    private static void onAttributes(EntityAttributeCreationEvent event) {
        event.put(XIAOQI.get(), XiaoqiEntity.createAttributes().build());
    }
}
