package me.aurora.companion.forge;

import net.minecraft.client.renderer.entity.EntityRendererProvider;

import software.bernie.geckolib.renderer.GeoEntityRenderer;

/**
 * 小七的渲染器：GeckoLib 骨骼模型 + 网格层（脸颊、眼片、围裙刺绣鲸鱼等 mesh 元素）。
 */
public class XiaoqiGeoRenderer extends GeoEntityRenderer<XiaoqiEntity> {

    public XiaoqiGeoRenderer(EntityRendererProvider.Context context) {
        super(context, new XiaoqiGeoModel());
        this.shadowRadius = 0.5F;
        this.addRenderLayer(new XiaoqiMeshLayer(this));
    }
}
