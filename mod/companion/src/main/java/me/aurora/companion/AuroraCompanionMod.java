package me.aurora.companion;

import net.fabricmc.api.ModInitializer;
import net.fabricmc.fabric.api.object.builder.v1.entity.FabricDefaultAttributeRegistry;
import net.minecraft.core.Registry;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.resources.ResourceLocation;
import net.minecraft.world.entity.EntityType;
import net.minecraft.world.entity.MobCategory;
import org.slf4j.Logger;
import org.slf4j.LoggerFactory;

/**
 * Aurora Companion 公共入口：注册小七实体类型与属性。
 *
 * <p>小七只在客户端世界生成（幽灵实体，服务端不可见）；外观是银铃（GLM 狐娘）
 * GeckoLib 模型（模型渲染与自动执行逻辑在客户端入口）。</p>
 */
public class AuroraCompanionMod implements ModInitializer {
    public static final String MOD_ID = "aurora-companion";
    public static final Logger LOGGER = LoggerFactory.getLogger(MOD_ID);
    public static final ResourceLocation XIAOQI_ID = ResourceLocation.fromNamespaceAndPath(MOD_ID, "xiaoqi");

    public static final EntityType<XiaoqiEntity> XIAOQI = Registry.register(
            BuiltInRegistries.ENTITY_TYPE,
            XIAOQI_ID,
            EntityType.Builder.<XiaoqiEntity>of(XiaoqiEntity::new, MobCategory.MISC)
                    .sized(0.6F, 1.85F)
                    .clientTrackingRange(10)
                    .build(MOD_ID + ":xiaoqi"));

    @Override
    public void onInitialize() {
        FabricDefaultAttributeRegistry.register(XIAOQI, XiaoqiEntity.createAttributes());
        LOGGER.info("Aurora Companion loaded (client entrypoint drives everything)");
    }
}
