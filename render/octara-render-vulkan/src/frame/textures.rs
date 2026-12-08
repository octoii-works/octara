use crate::{VulkanError, context::Device};
use ash::vk;
use std::sync::Arc;

pub(super) struct TextureLayout {
    device: Arc<Device>,
    pub(super) raw: vk::DescriptorSetLayout,
    sampler: vk::Sampler,
    count: u32,
}

impl TextureLayout {
    pub(super) fn new(device: Arc<Device>, count: u32) -> Result<Self, VulkanError> {
        let mut result = Self { device, raw: vk::DescriptorSetLayout::null(), sampler: vk::Sampler::null(), count };
        let raw = &result.device.raw;
        let stages = vk::ShaderStageFlags::FRAGMENT;
        let bindings = [
            vk::DescriptorSetLayoutBinding::default()
                .binding(0)
                .descriptor_type(vk::DescriptorType::SAMPLER)
                .descriptor_count(1)
                .stage_flags(stages),
            vk::DescriptorSetLayoutBinding::default()
                .binding(1)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .descriptor_count(count)
                .stage_flags(stages),
        ];
        let flags = [vk::DescriptorBindingFlags::empty(), vk::DescriptorBindingFlags::PARTIALLY_BOUND];
        let mut flags = vk::DescriptorSetLayoutBindingFlagsCreateInfo::default().binding_flags(&flags);
        let layout = vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings).push_next(&mut flags);
        // SAFETY: The selected profile checked descriptor indexing and capacity.
        unsafe {
            result.raw = raw.create_descriptor_set_layout(&layout, None)?;
            result.sampler = raw.create_sampler(
                &vk::SamplerCreateInfo::default()
                    .mag_filter(vk::Filter::LINEAR)
                    .min_filter(vk::Filter::LINEAR)
                    .mipmap_mode(vk::SamplerMipmapMode::LINEAR)
                    .max_lod(vk::LOD_CLAMP_NONE)
                    .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                    .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE),
                None,
            )?;
        }
        Ok(result)
    }
}

impl Drop for TextureLayout {
    fn drop(&mut self) {
        // SAFETY: All graphics frame slots retaining this layout have retired.
        unsafe {
            self.device.raw.destroy_sampler(self.sampler, None);
            self.device.raw.destroy_descriptor_set_layout(self.raw, None);
        }
    }
}

pub(super) struct Textures {
    layout: Arc<TextureLayout>,
    pool: vk::DescriptorPool,
    set: vk::DescriptorSet,
}

impl Textures {
    pub(super) fn new(layout: Arc<TextureLayout>) -> Result<Self, VulkanError> {
        let mut result = Self { layout, pool: vk::DescriptorPool::null(), set: vk::DescriptorSet::null() };
        let raw = &result.layout.device.raw;
        let sizes = [
            vk::DescriptorPoolSize::default().ty(vk::DescriptorType::SAMPLER).descriptor_count(1),
            vk::DescriptorPoolSize::default().ty(vk::DescriptorType::SAMPLED_IMAGE).descriptor_count(result.layout.count),
        ];
        // SAFETY: The pool and set are owned by this slot and match the shared layout.
        unsafe {
            result.pool = raw.create_descriptor_pool(&vk::DescriptorPoolCreateInfo::default().max_sets(1).pool_sizes(&sizes), None)?;
            result.set = raw.allocate_descriptor_sets(
                &vk::DescriptorSetAllocateInfo::default()
                    .descriptor_pool(result.pool)
                    .set_layouts(std::slice::from_ref(&result.layout.raw)),
            )?[0];
            let sampler = [vk::DescriptorImageInfo::default().sampler(result.layout.sampler)];
            raw.update_descriptor_sets(
                &[vk::WriteDescriptorSet::default()
                    .dst_set(result.set)
                    .dst_binding(0)
                    .descriptor_type(vk::DescriptorType::SAMPLER)
                    .image_info(&sampler)],
                &[],
            );
        }
        Ok(result)
    }

    pub(super) fn update(&self, sampled: &[(u32, vk::ImageView)]) {
        let infos: Vec<_> = sampled
            .iter()
            .map(|&(_, view)| vk::DescriptorImageInfo::default().image_view(view).image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL))
            .collect();
        let writes: Vec<_> = sampled
            .iter()
            .zip(&infos)
            .map(|(&(slot, _), info)| {
                vk::WriteDescriptorSet::default()
                    .dst_set(self.set)
                    .dst_binding(1)
                    .dst_array_element(slot)
                    .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                    .image_info(std::slice::from_ref(info))
            })
            .collect();
        // SAFETY: The previous slot has retired and all view leases outlive this frame.
        unsafe { self.layout.device.raw.update_descriptor_sets(&writes, &[]) };
    }

    pub(super) fn bind(&self, command: vk::CommandBuffer, layout: vk::PipelineLayout) {
        // SAFETY: The set belongs to the layout used by the frame fragment shader.
        unsafe { self.layout.device.raw.cmd_bind_descriptor_sets(command, vk::PipelineBindPoint::GRAPHICS, layout, 0, &[self.set], &[]) };
    }
}

impl Drop for Textures {
    fn drop(&mut self) {
        // SAFETY: The slot has retired and no pending command still reads the descriptor set.
        unsafe { self.layout.device.raw.destroy_descriptor_pool(self.pool, None) };
    }
}
