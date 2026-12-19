package me.aurora.companion;

import java.io.InputStreamReader;
import java.io.Reader;
import java.nio.charset.StandardCharsets;
import java.util.Map;
import java.util.Optional;

import com.google.gson.Gson;
import com.google.gson.annotations.SerializedName;
import com.mojang.blaze3d.vertex.PoseStack;
import com.mojang.blaze3d.vertex.VertexConsumer;

import net.minecraft.client.Minecraft;
import net.minecraft.client.renderer.MultiBufferSource;
import net.minecraft.client.renderer.RenderType;
import net.minecraft.resources.ResourceLocation;
import net.minecraft.server.packs.resources.Resource;

import software.bernie.geckolib.cache.object.GeoBone;
import software.bernie.geckolib.renderer.GeoRenderer;
import software.bernie.geckolib.renderer.layer.GeoRenderLayer;

/**
 * 把 bbmodel 里的网格元素（Blockbench 5.0 的 mesh：脸颊、眼片、裙侧垂链、
 * 迷你蓝鲸……）画出来。GeckoLib 4.8.4 能反序列化 poly_mesh 但渲染路径不读它，
 * 网格数据由模型转换脚本导出成 mesh/silver_bell_mesh.json：按骨骼分组的四边形，
 * 坐标是「格」单位，UV 已归一化，法线取顶点绕序的叉积。
 */
public class XiaoqiMeshLayer extends GeoRenderLayer<XiaoqiEntity> {

    private static final ResourceLocation MESH_DATA =
            ResourceLocation.fromNamespaceAndPath(AuroraCompanionMod.MOD_ID, "mesh/silver_bell_mesh.json");
    private static final ResourceLocation[] TEXTURES = {
            ResourceLocation.fromNamespaceAndPath(AuroraCompanionMod.MOD_ID, "textures/entity/silver_bell.png"),
            ResourceLocation.fromNamespaceAndPath(AuroraCompanionMod.MOD_ID, "textures/entity/silver_bell_mesh.png"),
    };
    private static MeshData cache;

    public XiaoqiMeshLayer(GeoRenderer<XiaoqiEntity> renderer) {
        super(renderer);
    }

    @Override
    public void renderForBone(PoseStack poseStack, XiaoqiEntity animatable, GeoBone bone, RenderType renderType,
            MultiBufferSource bufferSource, VertexConsumer buffer, float partialTick,
            int packedLight, int packedOverlay) {
        MeshData data = meshData();
        if (data == null || data.bones == null || bone.isHidden()) {
            return;
        }
        Map<String, float[][]> byTexture = data.bones.get(bone.getName());
        if (byTexture == null) {
            return;
        }
        PoseStack.Pose pose = poseStack.last();
        for (Map.Entry<String, float[][]> entry : byTexture.entrySet()) {
            int index;
            try {
                index = Integer.parseInt(entry.getKey());
            } catch (NumberFormatException e) {
                continue;
            }
            if (index < 0 || index >= TEXTURES.length) {
                continue;
            }
            VertexConsumer consumer = bufferSource.getBuffer(RenderType.entityCutoutNoCull(TEXTURES[index]));
            for (float[] quad : entry.getValue()) {
                for (int i = 0; i < 4; i++) {
                    int o = 3 + i * 5;
                    consumer.addVertex(pose, quad[o], quad[o + 1], quad[o + 2])
                            .setColor(255, 255, 255, 255)
                            .setUv(quad[o + 3], quad[o + 4])
                            .setOverlay(packedOverlay)
                            .setLight(packedLight)
                            .setNormal(pose, quad[0], quad[1], quad[2]);
                }
            }
        }
    }

    private static MeshData meshData() {
        if (cache != null) {
            return cache;
        }
        Optional<Resource> resource = Minecraft.getInstance().getResourceManager().getResource(MESH_DATA);
        if (resource.isEmpty()) {
            AuroraCompanionMod.LOGGER.warn("小七网格数据缺失：{}", MESH_DATA);
            cache = MeshData.EMPTY;
            return cache;
        }
        try (Reader reader = new InputStreamReader(resource.get().open(), StandardCharsets.UTF_8)) {
            cache = new Gson().fromJson(reader, MeshData.class);
        } catch (Exception e) {
            AuroraCompanionMod.LOGGER.warn("小七网格数据读取失败：{}", MESH_DATA, e);
            cache = MeshData.EMPTY;
        }
        if (cache == null) {
            cache = MeshData.EMPTY;
        }
        return cache;
    }

    private static final class MeshData {
        static final MeshData EMPTY = new MeshData();

        @SerializedName("texture_size")
        int[] textureSize;
        Map<String, Map<String, float[][]>> bones;
    }
}
