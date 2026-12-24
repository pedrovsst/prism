//! Desenha as malhas e as texturas do egui com Direct3D 11.
use super::{buffer, pixel_shader, vertex_shader, write, Constants};
use egui::epaint::{ClippedPrimitive, ImageData, Mesh, Primitive, Vertex};
use egui::{TextureId, TexturesDelta};
use std::collections::HashMap;
use windows::core::{s, Result};
use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;

struct Texture {
    tex: ID3D11Texture2D,
    view: ID3D11ShaderResourceView,
}

pub struct Painter {
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    layout: ID3D11InputLayout,
    screen: Constants,
    vertices: (ID3D11Buffer, usize),
    indices: (ID3D11Buffer, usize),
    textures: HashMap<TextureId, Texture>,
    /// Início dos vértices e dos índices de cada forma nos buffers
    offsets: Vec<(i32, u32)>,
}

const VERTEX: u32 = std::mem::size_of::<Vertex>() as u32;

impl Painter {
    pub fn new(dev: &ID3D11Device) -> Result<Self> {
        let (vs, code) = vertex_shader(dev, s!("VsUi"))?;
        let item = |name, format, offset| D3D11_INPUT_ELEMENT_DESC {
            SemanticName: name,
            Format: format,
            AlignedByteOffset: offset,
            InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA,
            ..Default::default()
        };
        let desc = [
            item(s!("POSITION"), DXGI_FORMAT_R32G32_FLOAT, std::mem::offset_of!(Vertex, pos) as u32),
            item(s!("TEXCOORD"), DXGI_FORMAT_R32G32_FLOAT, std::mem::offset_of!(Vertex, uv) as u32),
            item(s!("COLOR"), DXGI_FORMAT_R8G8B8A8_UNORM, std::mem::offset_of!(Vertex, color) as u32),
        ];
        let mut layout = None;
        unsafe { dev.CreateInputLayout(&desc, &code, Some(&mut layout))? };
        Ok(Self {
            vs,
            ps: pixel_shader(dev, s!("PsUi"))?,
            layout: layout.expect("criou"),
            screen: Constants::new::<[f32; 4]>(dev)?,
            vertices: (buffer(dev, 8192 * VERTEX, D3D11_BIND_VERTEX_BUFFER)?, 8192),
            indices: (buffer(dev, 16384 * 4, D3D11_BIND_INDEX_BUFFER)?, 16384),
            textures: HashMap::new(),
            offsets: vec![],
        })
    }

    pub fn set_textures(&mut self, dev: &ID3D11Device, ctx: &ID3D11DeviceContext, delta: &TexturesDelta) -> Result<()> {
        for (id, parts) in &delta.set {
            for part in parts {
                let ImageData::Color(img) = &part.image;
                let [w, h] = img.resolution();
                let pitch = w as u32 * 4;
                let data = img.as_raw();
                match (part.pos, self.textures.get(id)) {
                    (Some([x, y]), Some(old)) => {
                        let area = D3D11_BOX {
                            left: x as u32,
                            top: y as u32,
                            right: (x + w) as u32,
                            bottom: (y + h) as u32,
                            front: 0,
                            back: 1,
                        };
                        unsafe { ctx.UpdateSubresource(&old.tex, 0, Some(&area), data.as_ptr() as _, pitch, 0) };
                    }
                    (None, _) => {
                        let desc = D3D11_TEXTURE2D_DESC {
                            Width: w as u32,
                            Height: h as u32,
                            MipLevels: 1,
                            ArraySize: 1,
                            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                            ..Default::default()
                        };
                        let init = D3D11_SUBRESOURCE_DATA {
                            pSysMem: data.as_ptr() as _,
                            SysMemPitch: pitch,
                            SysMemSlicePitch: 0,
                        };
                        let (mut tex, mut view) = (None, None);
                        unsafe {
                            dev.CreateTexture2D(&desc, Some(&init), Some(&mut tex))?;
                            let tex = tex.expect("criou");
                            dev.CreateShaderResourceView(&tex, None, Some(&mut view))?;
                            self.textures.insert(*id, Texture { tex, view: view.expect("criou") });
                        }
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }

    pub fn free_textures(&mut self, delta: &TexturesDelta) {
        for id in &delta.free {
            self.textures.remove(id);
        }
    }

    /// Junta todas as malhas do quadro em dois buffers só.
    pub fn upload(
        &mut self,
        dev: &ID3D11Device,
        ctx: &ID3D11DeviceContext,
        shapes: &[ClippedPrimitive],
        screen: (f32, f32),
    ) -> Result<()> {
        let (mut vertices, mut indices) = (Vec::<Vertex>::new(), Vec::<u32>::new());
        self.offsets.clear();
        for shape in shapes {
            self.offsets.push((vertices.len() as i32, indices.len() as u32));
            if let Primitive::Mesh(m) = &shape.primitive {
                vertices.extend_from_slice(&m.vertices);
                indices.extend_from_slice(&m.indices);
            }
        }
        if vertices.len() > self.vertices.1 {
            let room = vertices.len().next_power_of_two();
            self.vertices = (buffer(dev, room as u32 * VERTEX, D3D11_BIND_VERTEX_BUFFER)?, room);
        }
        if indices.len() > self.indices.1 {
            let room = indices.len().next_power_of_two();
            self.indices = (buffer(dev, room as u32 * 4, D3D11_BIND_INDEX_BUFFER)?, room);
        }
        if !indices.is_empty() {
            write(ctx, &self.vertices.0, &vertices)?;
            write(ctx, &self.indices.0, &indices)?;
        }
        self.screen.set(ctx, &[screen.0, screen.1, 0.0, 0.0])
    }

    pub fn bind(&self, ctx: &ID3D11DeviceContext) {
        unsafe {
            ctx.IASetInputLayout(&self.layout);
            ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            ctx.IASetVertexBuffers(0, 1, Some(&Some(self.vertices.0.clone())), Some(&VERTEX), Some(&0));
            ctx.IASetIndexBuffer(&self.indices.0, DXGI_FORMAT_R32_UINT, 0);
            ctx.VSSetShader(&self.vs, None);
            ctx.PSSetShader(&self.ps, None);
            ctx.VSSetConstantBuffers(0, Some(&[Some(self.screen.0.clone())]));
        }
    }

    pub fn draw(&self, ctx: &ID3D11DeviceContext, index: usize, mesh: &Mesh) {
        let (Some(tex), Some(&(vertex, first))) = (self.textures.get(&mesh.texture_id), self.offsets.get(index))
        else {
            return;
        };
        unsafe {
            ctx.PSSetShaderResources(0, Some(&[Some(tex.view.clone())]));
            ctx.DrawIndexed(mesh.indices.len() as u32, first, vertex);
        }
    }
}
