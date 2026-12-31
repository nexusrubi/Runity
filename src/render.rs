//! OpenGL ES 3 / WebGL 2 renderer: shadowed PBR-style shading, sky, grid, outlines, particles.
use crate::mesh;
use crate::scene::*;
use egui_glow::glow::{self, HasContext};
use glam::{Mat4, Vec3};
use std::collections::HashMap;

pub struct Item {
    pub id: Id,
    pub mesh: String,
    pub model: Mat4,
    pub mat: Material,
    pub tint: Rgb,
    pub shadow: bool,
    pub outline: bool,
}
pub struct Lamp {
    pub pos: Vec3,
    pub dir: Vec3,
    pub color: Vec3,
    pub range: f32,
    /// Cosine of the spot half angle, or -2 for a point light.
    pub cone: f32,
}
pub struct Dot {
    pub pos: Vec3,
    pub size: f32,
    pub color: [f32; 4],
    pub additive: bool,
}
pub struct Frame {
    pub view: Mat4,
    pub proj: Mat4,
    pub eye: Vec3,
    pub focus: Vec3,
    pub items: Vec<Item>,
    pub sun: Option<(Vec3, Vec3, bool)>,
    pub lamps: Vec<Lamp>,
    pub dots: Vec<Dot>,
    pub env: Env,
    pub grid: bool,
}

impl Frame {
    /// Collects everything visible in a scene.
    pub fn build(objs: &[Object], mats: &[Material], env: &Env, view: Mat4, proj: Mat4, focus: Vec3, sel: Option<Id>) -> Self {
        let ws = world_matrices(objs);
        let picked = sel.map(|s| subtree(objs, s)).unwrap_or_default();
        let mut f = Frame { view, proj, eye: view.inverse().w_axis.truncate(), focus, items: vec![], sun: None, lamps: vec![], dots: vec![], env: env.clone(), grid: false };
        let find = |n: &str| mats.iter().find(|m| m.name == n).cloned().unwrap_or(Material::new("Default", [0.8; 3], 0.0, 0.5, Texture::None));
        for (o, (m, active)) in objs.iter().zip(ws) {
            if !active {
                continue;
            }
            let outline = picked.contains(&o.id);
            let dir = m.transform_vector3(Vec3::NEG_Z).normalize_or_zero();
            for c in &o.comps {
                match c {
                    Comp::Mesh(r) => f.items.push(Item { id: o.id, mesh: r.mesh.clone(), model: m, mat: find(&r.material), tint: r.tint, shadow: r.shadows, outline }),
                    Comp::Terrain(t) => f.items.push(Item { id: o.id, mesh: t.mesh_key(), model: m, mat: find(&t.material), tint: [1.0; 3], shadow: true, outline: false }),
                    Comp::Light(l) => {
                        let col = Vec3::from(l.color).powf(2.2) * l.intensity;
                        if l.kind == LightKind::Directional {
                            if f.sun.is_none() {
                                f.sun = Some((dir, col, l.shadows));
                            }
                        } else if f.lamps.len() < 8 {
                            let cone = if l.kind == LightKind::Spot { (l.angle * 0.5).to_radians().cos() } else { -2.0 };
                            f.lamps.push(Lamp { pos: m.w_axis.truncate(), dir, color: col, range: l.range, cone });
                        }
                    }
                    _ => {}
                }
            }
        }
        f
    }
}

const VS: &str = r#"
layout(location=0) in vec3 a_pos; layout(location=1) in vec3 a_nrm;
uniform mat4 u_vp, u_model, u_shadow; uniform vec3 u_scale; uniform vec2 u_px; uniform float u_outline;
out vec3 v_pos, v_nrm, v_lp, v_ln; out vec4 v_sh;
void main(){
  vec4 w = u_model*vec4(a_pos,1.0); v_pos=w.xyz; v_lp=a_pos*u_scale; v_ln=a_nrm;
  v_nrm = mat3(u_model)*(a_nrm/max(u_scale*u_scale,vec3(1e-6)));
  v_sh = u_shadow*vec4(w.xyz+normalize(v_nrm)*0.03,1.0);
  gl_Position = u_vp*w;
  if(u_outline>0.0){ vec4 c=u_vp*(u_model*vec4(a_pos+normalize(a_pos+a_nrm*0.01)*0.1/u_scale,1.0));
    vec2 d=c.xy/c.w-gl_Position.xy/gl_Position.w; gl_Position.xy += normalize(d+1e-6)*u_px*u_outline*gl_Position.w; }
}"#;
const FS: &str = r#"
in vec3 v_pos, v_nrm, v_lp, v_ln; in vec4 v_sh; out vec4 o;
uniform vec3 u_eye,u_color,u_sund,u_sunc,u_sky,u_hor,u_gnd; uniform vec4 u_mat; uniform float u_amb,u_fog,u_outline,u_tile; uniform int u_tex,u_nl,u_shon;
uniform vec4 u_lp[8]; uniform vec4 u_lc[8]; uniform vec3 u_ld[8]; uniform highp sampler2DShadow u_map;
float h2(vec2 p){ p=fract(p*vec2(123.34,456.21)); p+=dot(p,p+45.32); return fract(p.x*p.y); }
float ns(vec2 p){ vec2 i=floor(p),f=fract(p); f=f*f*(3.-2.*f); return mix(mix(h2(i),h2(i+vec2(1,0)),f.x),mix(h2(i+vec2(0,1)),h2(i+1.),f.x),f.y); }
vec3 surf(vec3 c){
  vec3 a=abs(v_ln); vec2 p = a.y>a.x&&a.y>a.z ? v_lp.xz : (a.x>a.z ? v_lp.zy : v_lp.xy); p*=u_tile;
  if(u_tex==1){ vec2 g=floor(p); return c*mix(0.55,1.0,mod(g.x+g.y,2.0)); }
  if(u_tex==2){ vec2 q=p*vec2(2.,4.); q.x+=0.5*mod(floor(q.y),2.); vec2 f=fract(q); float m=step(0.05,f.x)*step(0.1,f.y); return mix(vec3(0.42),c*(0.75+0.4*h2(floor(q))),m); }
  if(u_tex==3){ vec2 q=p*vec2(3.,1.); float pl=floor(q.x); float g=ns(vec2(p.x*38.,p.y*2.+pl*9.)); float e=step(0.03,fract(q.x)); return c*(0.62+0.25*g+0.2*h2(vec2(pl,3.)))*mix(0.5,1.,e); }
  if(u_tex==4){ float n=ns(p*0.7)*0.5+ns(p*4.)*0.3+ns(p*19.)*0.3; return c*(0.6+0.65*n); }
  if(u_tex==5){ vec2 f=abs(fract(p)-0.5), k=abs(fract(p*0.2)-0.5); float w=0.5-max(f.x,f.y), z=0.5-max(k.x,k.y); return c*(1.0+0.35*(1.-smoothstep(0.0,0.02,w))+0.5*(1.-smoothstep(0.0,0.008,z))); }
  return c; }
vec3 lit(vec3 N,vec3 V,vec3 L,vec3 alb,vec3 f0,float r){
  float nl=max(dot(N,L),0.); if(nl<=0.) return vec3(0); vec3 H=normalize(L+V); float nh=max(dot(N,H),0.), nv=max(dot(N,V),1e-3), a=r*r, a2=a*a;
  float d=nh*nh*(a2-1.)+1.; float D=a2/(3.1416*d*d); float k=a*.5+.03; float G=1./((nl*(1.-k)+k)*(nv*(1.-k)+k)*4.);
  vec3 F=f0+(1.-f0)*pow(1.-max(dot(H,V),0.),5.); return (alb*(1.-F)+D*G*F)*nl; }
vec3 skyc(vec3 d){ vec3 s=pow(u_sky,vec3(2.2)),h=pow(u_hor,vec3(2.2)),g=pow(u_gnd,vec3(2.2)); return d.y>0.? mix(h,s,pow(min(d.y,1.),0.55)) : mix(h,g,min(-d.y*4.,1.)); }
void main(){
  if(u_outline>0.0){ o=vec4(1.0,0.42,0.05,1.0); return; }
  vec3 N=normalize(v_nrm), V=normalize(u_eye-v_pos); if(!gl_FrontFacing) N=-N;
  vec3 alb=surf(pow(u_color,vec3(2.2))); float metal=u_mat.x, r=clamp(1.-u_mat.y,0.06,1.); vec3 f0=mix(vec3(0.04),alb,metal); vec3 dif=alb*(1.-metal);
  float s=1.; if(u_shon==1){ vec3 q=v_sh.xyz/v_sh.w*0.5+0.5; if(all(greaterThan(q,vec3(0.)))&&all(lessThan(q,vec3(1.)))){ s=0.; float t=1./2048.; for(int y=-1;y<=1;y++) for(int x=-1;x<=1;x++) s+=texture(u_map,vec3(q.xy+vec2(x,y)*t,q.z-0.0008)); s/=9.; } }
  vec3 c=lit(N,V,-u_sund,dif,f0,r)*u_sunc*1.9*s;
  for(int i=0;i<u_nl;i++){ vec3 l=u_lp[i].xyz-v_pos; float d=length(l); l/=d; float at=clamp(1.-pow(d/u_lp[i].w,4.),0.,1.); at=at*at*4./(d*d+1.); if(u_lc[i].w>-1.5) at*=smoothstep(u_lc[i].w,mix(u_lc[i].w,1.,0.35),dot(-l,u_ld[i])); c+=lit(N,V,l,dif,f0,r)*u_lc[i].rgb*at; }
  vec3 amb=mix(skyc(vec3(0,-1,0)),skyc(vec3(0,1,0))*0.5+skyc(vec3(1,0.02,0))*0.5,N.y*0.5+0.5);
  vec3 R=reflect(-V,N); vec3 fr=f0+(max(vec3(1.-r),f0)-f0)*pow(1.-max(dot(N,V),0.),5.);
  c+=(dif*amb*0.8+fr*mix(skyc(R),amb,r)*(1.-r*0.6))*u_amb; c+=alb*u_mat.z*3.;
  float fg=1.-exp(-pow(length(u_eye-v_pos)*u_fog*0.02,1.5)); c=mix(c,skyc(vec3(1,0.02,0)),fg);
  c=c*(2.51*c+.03)/(c*(2.43*c+.59)+.14); o=vec4(pow(clamp(c,0.,1.),vec3(1./2.2)),1.0);
}"#;
const SKY_VS: &str = "out vec2 v; void main(){ v=vec2(float((gl_VertexID<<1)&2),float(gl_VertexID&2))*2.0-1.0; gl_Position=vec4(v,0.99999,1.0); }";
const SKY_FS: &str = r#"in vec2 v; out vec4 o; uniform mat4 u_inv; uniform vec3 u_eye,u_sky,u_hor,u_gnd,u_sund,u_sunc;
void main(){ vec4 p=u_inv*vec4(v,1.,1.); vec4 q=u_inv*vec4(v,-1.,1.); vec3 d=normalize(p.xyz/p.w-q.xyz/q.w);
 vec3 s=pow(u_sky,vec3(2.2)),h=pow(u_hor,vec3(2.2)),g=pow(u_gnd,vec3(2.2)); vec3 c=d.y>0.?mix(h,s,pow(d.y,0.55)):mix(h,g,min(-d.y*4.,1.));
 float k=max(dot(d,-u_sund),0.); if(d.y>-0.02) c+=u_sunc*(smoothstep(0.9993,0.9997,k)*4.+pow(k,350.)*0.5+pow(k,12.)*0.08);
 c=c*(2.51*c+.03)/(c*(2.43*c+.59)+.14); o=vec4(pow(clamp(c,0.,1.),vec3(1./2.2)),1.); }"#;
const GRID_VS: &str = "out vec3 w; uniform mat4 u_vp; uniform vec3 u_eye; void main(){ vec2 c=vec2(float(gl_VertexID&1),float(gl_VertexID>>1))*2.0-1.0; w=vec3(c.x*150.0+u_eye.x,0.0,c.y*150.0+u_eye.z); gl_Position=u_vp*vec4(w,1.0); }";
const GRID_FS: &str = r#"in vec3 w; out vec4 o; uniform vec3 u_eye;
float g(float s){ vec2 p=w.xz/s, f=abs(fract(p-0.5)-0.5)/fwidth(p); return 1.-min(min(f.x,f.y),1.); }
void main(){ float a=max(g(1.)*0.22,g(10.)*0.45); a*=1.-smoothstep(25.,130.,length(w-u_eye)); vec3 c=vec3(0.78); vec2 d=abs(w.xz)/fwidth(w.xz);
 if(d.y<1.2){c=vec3(0.85,0.3,0.3);a=max(a,.5);} if(d.x<1.2){c=vec3(0.3,0.5,0.9);a=max(a,.5);} o=vec4(c*a,a); }"#;
const DOT_VS: &str = "layout(location=0) in vec3 p; layout(location=1) in vec2 u; layout(location=2) in vec4 c; uniform mat4 u_vp; out vec2 v; out vec4 k; void main(){ v=u; k=c; gl_Position=u_vp*vec4(p,1.0); }";
const DOT_FS: &str = "in vec2 v; in vec4 k; out vec4 o; void main(){ float a=1.-smoothstep(0.2,1.,length(v)); a*=a; o=vec4(k.rgb*a*abs(k.a), k.a<0. ? 0. : a*k.a); }";
const SH_VS: &str = "layout(location=0) in vec3 a_pos; uniform mat4 u_vp,u_model; void main(){ gl_Position=u_vp*u_model*vec4(a_pos,1.0); }";
const SH_FS: &str = "void main(){}";

struct Prog {
    p: glow::Program,
    loc: HashMap<String, Option<glow::UniformLocation>>,
}
impl Prog {
    fn new(gl: &glow::Context, vs: &str, fs: &str) -> Self {
        unsafe {
            let head = if gl.version().is_embedded || cfg!(any(target_arch = "wasm32", target_os = "android")) {
                "#version 300 es\nprecision highp float; precision highp int;\n"
            } else {
                "#version 330 core\n"
            };
            let p = gl.create_program().expect("program");
            for (kind, src) in [(glow::VERTEX_SHADER, vs), (glow::FRAGMENT_SHADER, fs)] {
                let s = gl.create_shader(kind).expect("shader");
                gl.shader_source(s, &format!("{head}{src}"));
                gl.compile_shader(s);
                if !gl.get_shader_compile_status(s) {
                    log::error!("shader: {}", gl.get_shader_info_log(s));
                }
                gl.attach_shader(p, s);
            }
            gl.link_program(p);
            if !gl.get_program_link_status(p) {
                log::error!("link: {}", gl.get_program_info_log(p));
            }
            Self { p, loc: HashMap::new() }
        }
    }
    fn at(&mut self, gl: &glow::Context, n: &str) -> Option<glow::UniformLocation> {
        if let Some(l) = self.loc.get(n) {
            return l.clone();
        }
        let l = unsafe { gl.get_uniform_location(self.p, n) };
        self.loc.insert(n.into(), l.clone());
        l
    }
    fn m4(&mut self, gl: &glow::Context, n: &str, m: Mat4) {
        let l = self.at(gl, n);
        unsafe { gl.uniform_matrix_4_f32_slice(l.as_ref(), false, &m.to_cols_array()) }
    }
    fn v3(&mut self, gl: &glow::Context, n: &str, v: impl Into<[f32; 3]>) {
        let (l, v) = (self.at(gl, n), v.into());
        unsafe { gl.uniform_3_f32(l.as_ref(), v[0], v[1], v[2]) }
    }
    fn v4(&mut self, gl: &glow::Context, n: &str, v: [f32; 4]) {
        let l = self.at(gl, n);
        unsafe { gl.uniform_4_f32(l.as_ref(), v[0], v[1], v[2], v[3]) }
    }
    fn f(&mut self, gl: &glow::Context, n: &str, v: f32) {
        let l = self.at(gl, n);
        unsafe { gl.uniform_1_f32(l.as_ref(), v) }
    }
    fn i(&mut self, gl: &glow::Context, n: &str, v: i32) {
        let l = self.at(gl, n);
        unsafe { gl.uniform_1_i32(l.as_ref(), v) }
    }
}

pub struct Renderer {
    main: Prog,
    sky: Prog,
    grid: Prog,
    dots: Prog,
    shadow: Prog,
    empty: glow::VertexArray,
    dot_vao: glow::VertexArray,
    dot_vbo: glow::Buffer,
    fbo: glow::Framebuffer,
    /// What the window draws into. It is not the usual 'none' on iOS.
    screen: Option<glow::Framebuffer>,
    map: glow::Texture,
    meshes: HashMap<String, (glow::VertexArray, [glow::Buffer; 2], i32)>,
}

const MAP: i32 = 2048;

fn bytes<T: Copy>(v: &[T]) -> &[u8] {
    // Only used with f32 and u32 slices, which have no padding.
    unsafe { std::slice::from_raw_parts(v.as_ptr().cast(), std::mem::size_of_val(v)) }
}

impl Renderer {
    pub fn new(gl: &glow::Context) -> Self {
        unsafe {
            let screen = if cfg!(target_os = "ios") { gl.get_parameter_framebuffer(glow::FRAMEBUFFER_BINDING) } else { None };
            let map = gl.create_texture().expect("texture");
            gl.bind_texture(glow::TEXTURE_2D, Some(map));
            gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::DEPTH_COMPONENT24 as i32, MAP, MAP, 0, glow::DEPTH_COMPONENT, glow::UNSIGNED_INT, glow::PixelUnpackData::Slice(None));
            for (k, v) in [
                (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
                (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
                (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
                (glow::TEXTURE_COMPARE_MODE, glow::COMPARE_REF_TO_TEXTURE),
                (glow::TEXTURE_COMPARE_FUNC, glow::LEQUAL),
            ] {
                gl.tex_parameter_i32(glow::TEXTURE_2D, k, v as i32);
            }
            let fbo = gl.create_framebuffer().expect("framebuffer");
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
            gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::DEPTH_ATTACHMENT, glow::TEXTURE_2D, Some(map), 0);
            gl.draw_buffers(&[glow::NONE]);
            gl.read_buffer(glow::NONE);
            gl.bind_framebuffer(glow::FRAMEBUFFER, screen);
            let dot_vao = gl.create_vertex_array().expect("vao");
            let dot_vbo = gl.create_buffer().expect("vbo");
            gl.bind_vertex_array(Some(dot_vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(dot_vbo));
            for (i, n, off) in [(0, 3, 0), (1, 2, 12), (2, 4, 20)] {
                gl.enable_vertex_attrib_array(i);
                gl.vertex_attrib_pointer_f32(i, n, glow::FLOAT, false, 36, off);
            }
            gl.bind_vertex_array(None);
            Self {
                main: Prog::new(gl, VS, FS),
                sky: Prog::new(gl, SKY_VS, SKY_FS),
                grid: Prog::new(gl, GRID_VS, GRID_FS),
                dots: Prog::new(gl, DOT_VS, DOT_FS),
                shadow: Prog::new(gl, SH_VS, SH_FS),
                empty: gl.create_vertex_array().expect("vao"),
                dot_vao,
                dot_vbo,
                fbo,
                screen,
                map,
                meshes: HashMap::new(),
            }
        }
    }

    fn mesh(&mut self, gl: &glow::Context, key: &str) -> (glow::VertexArray, i32) {
        if let Some((v, _, n)) = self.meshes.get(key) {
            return (*v, *n);
        }
        unsafe {
            // Editing a terrain makes many one-off meshes, so drop old ones.
            if key.starts_with("terrain:") && self.meshes.keys().filter(|k| k.starts_with("terrain:")).count() > 6 {
                self.meshes.retain(|k, (v, b, _)| {
                    let keep = !k.starts_with("terrain:");
                    if !keep {
                        gl.delete_vertex_array(*v);
                        b.iter().for_each(|b| gl.delete_buffer(*b));
                    }
                    keep
                });
            }
            let m = mesh::build(key);
            let data: Vec<f32> = m.pos.iter().zip(&m.nrm).flat_map(|(p, n)| [p.x, p.y, p.z, n.x, n.y, n.z]).collect();
            let vao = gl.create_vertex_array().expect("vao");
            let b = [gl.create_buffer().expect("vbo"), gl.create_buffer().expect("ibo")];
            gl.bind_vertex_array(Some(vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(b[0]));
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes(&data), glow::STATIC_DRAW);
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(b[1]));
            gl.buffer_data_u8_slice(glow::ELEMENT_ARRAY_BUFFER, bytes(&m.idx), glow::STATIC_DRAW);
            for i in 0..2 {
                gl.enable_vertex_attrib_array(i);
                gl.vertex_attrib_pointer_f32(i, 3, glow::FLOAT, false, 24, i as i32 * 12);
            }
            gl.bind_vertex_array(None);
            self.meshes.insert(key.into(), (vao, b, m.idx.len() as i32));
            (vao, m.idx.len() as i32)
        }
    }

    /// Draws a frame into the default framebuffer. `vp` is x, y (from the bottom), width, height in pixels.
    pub fn draw(&mut self, gl: &glow::Context, f: &Frame, vp: [i32; 4]) {
        let (sun_dir, sun_col, shadows) = f.sun.unwrap_or((Vec3::NEG_Y, Vec3::ZERO, false));
        let up = if sun_dir.y.abs() > 0.98 { Vec3::X } else { Vec3::Y };
        let half = 32.0;
        let lv = glam::camera::rh::view::look_to_mat4(Vec3::ZERO, sun_dir, up);
        // Snap to whole texels so shadow edges do not shimmer while the camera moves.
        let c = lv.transform_point3(f.focus);
        let texel = 2.0 * half / MAP as f32;
        let c = Vec3::new((c.x / texel).round() * texel, (c.y / texel).round() * texel, c.z);
        let sh = glam::camera::rh::proj::opengl::orthographic(c.x - half, c.x + half, c.y - half, c.y + half, -c.z - 90.0, -c.z + 90.0) * lv;
        let meshes: Vec<_> = f.items.iter().map(|i| self.mesh(gl, &i.mesh)).collect();
        let pv = f.proj * f.view;
        unsafe {
            gl.disable(glow::BLEND);
            gl.disable(glow::CULL_FACE);
            gl.enable(glow::DEPTH_TEST);
            gl.depth_func(glow::LEQUAL);
            gl.depth_mask(true);
            gl.clear_depth_f32(1.0);
            if shadows {
                gl.disable(glow::SCISSOR_TEST);
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.fbo));
                gl.viewport(0, 0, MAP, MAP);
                gl.clear(glow::DEPTH_BUFFER_BIT);
                gl.enable(glow::POLYGON_OFFSET_FILL);
                gl.polygon_offset(1.5, 3.0);
                gl.use_program(Some(self.shadow.p));
                self.shadow.m4(gl, "u_vp", sh);
                for (i, (vao, n)) in f.items.iter().zip(&meshes).filter(|(i, _)| i.shadow) {
                    self.shadow.m4(gl, "u_model", i.model);
                    gl.bind_vertex_array(Some(*vao));
                    gl.draw_elements(glow::TRIANGLES, *n, glow::UNSIGNED_INT, 0);
                }
                gl.disable(glow::POLYGON_OFFSET_FILL);
                gl.bind_framebuffer(glow::FRAMEBUFFER, self.screen);
                gl.enable(glow::SCISSOR_TEST);
            }
            gl.viewport(vp[0], vp[1], vp[2], vp[3]);
            gl.clear(glow::DEPTH_BUFFER_BIT);
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.map));

            let p = &mut self.main;
            gl.use_program(Some(p.p));
            p.m4(gl, "u_vp", pv);
            p.m4(gl, "u_shadow", sh);
            p.i(gl, "u_map", 0);
            p.i(gl, "u_shon", shadows as i32);
            p.v3(gl, "u_eye", f.eye);
            p.v3(gl, "u_sund", sun_dir);
            p.v3(gl, "u_sunc", sun_col);
            p.v3(gl, "u_sky", f.env.sky);
            p.v3(gl, "u_hor", f.env.horizon);
            p.v3(gl, "u_gnd", f.env.ground);
            p.f(gl, "u_amb", f.env.ambient);
            p.f(gl, "u_fog", f.env.fog);
            p.i(gl, "u_nl", f.lamps.len() as i32);
            for (i, l) in f.lamps.iter().enumerate() {
                p.v4(gl, &format!("u_lp[{i}]"), l.pos.extend(l.range).into());
                p.v4(gl, &format!("u_lc[{i}]"), l.color.extend(l.cone).into());
                p.v3(gl, &format!("u_ld[{i}]"), l.dir);
            }
            let px = p.at(gl, "u_px");
            gl.uniform_2_f32(px.as_ref(), 2.0 / vp[2].max(1) as f32, 2.0 / vp[3].max(1) as f32);
            for pass in 0..2 {
                p.f(gl, "u_outline", if pass == 0 { 0.0 } else { 3.0 * (vp[3] as f32 / 700.0).max(1.0) });
                if pass == 1 {
                    gl.enable(glow::CULL_FACE);
                    gl.cull_face(glow::FRONT);
                }
                for (i, (vao, n)) in f.items.iter().zip(&meshes).filter(|(i, _)| pass == 0 || i.outline) {
                    p.m4(gl, "u_model", i.model);
                    p.v3(gl, "u_scale", i.model.to_scale_rotation_translation().0.abs().max(Vec3::splat(1e-4)));
                    let m = &i.mat;
                    p.v3(gl, "u_color", [m.color[0] * i.tint[0], m.color[1] * i.tint[1], m.color[2] * i.tint[2]]);
                    p.v4(gl, "u_mat", [m.metallic, m.smoothness, m.emission, 0.0]);
                    p.i(gl, "u_tex", m.texture as i32);
                    p.f(gl, "u_tile", m.tiling);
                    gl.bind_vertex_array(Some(*vao));
                    gl.draw_elements(glow::TRIANGLES, *n, glow::UNSIGNED_INT, 0);
                }
            }
            gl.disable(glow::CULL_FACE);

            let p = &mut self.sky;
            gl.use_program(Some(p.p));
            p.m4(gl, "u_inv", pv.inverse());
            p.v3(gl, "u_sky", f.env.sky);
            p.v3(gl, "u_hor", f.env.horizon);
            p.v3(gl, "u_gnd", f.env.ground);
            p.v3(gl, "u_sund", sun_dir);
            p.v3(gl, "u_sunc", sun_col);
            gl.bind_vertex_array(Some(self.empty));
            gl.draw_arrays(glow::TRIANGLES, 0, 3);

            gl.enable(glow::BLEND);
            gl.blend_equation(glow::FUNC_ADD);
            gl.blend_func(glow::ONE, glow::ONE_MINUS_SRC_ALPHA);
            gl.depth_mask(false);
            if f.grid {
                let p = &mut self.grid;
                gl.use_program(Some(p.p));
                p.m4(gl, "u_vp", pv);
                p.v3(gl, "u_eye", f.eye);
                gl.draw_arrays(glow::TRIANGLE_STRIP, 0, 4);
            }
            if !f.dots.is_empty() {
                let inv = f.view.inverse();
                let (r, u) = (inv.x_axis.truncate(), inv.y_axis.truncate());
                let mut v: Vec<f32> = Vec::with_capacity(f.dots.len() * 54);
                for d in &f.dots {
                    for (x, y) in [(-1., -1.), (1., -1.), (1., 1.), (-1., -1.), (1., 1.), (-1., 1.)] {
                        let q = d.pos + (r * x + u * y) * d.size * 0.5;
                        // Negative alpha tells the shader to blend additively.
                        let a = if d.additive { -d.color[3] } else { d.color[3] };
                        v.extend([q.x, q.y, q.z, x, y, d.color[0], d.color[1], d.color[2], a]);
                    }
                }
                gl.use_program(Some(self.dots.p));
                self.dots.m4(gl, "u_vp", pv);
                gl.bind_vertex_array(Some(self.dot_vao));
                gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.dot_vbo));
                gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes(&v), glow::STREAM_DRAW);
                gl.draw_arrays(glow::TRIANGLES, 0, (v.len() / 9) as i32);
            }
            gl.bind_vertex_array(None);
            gl.depth_mask(true);
            gl.disable(glow::DEPTH_TEST);
        }
    }
}
