//! OpenGL ES 3 / WebGL 2 renderer: shadowed PBR-style shading, sky, grid, outlines, particles.
use crate::{assets, mesh};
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
    /// Where this item's joints start in the frame's list, or -1.
    pub bones: i32,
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
    pub bones: Vec<Mat4>,
    pub env: Env,
    pub grid: bool,
}

impl Frame {
    /// Collects everything visible in a scene.
    pub fn build(objs: &[Object], mats: &[Material], env: &Env, view: Mat4, proj: Mat4, focus: Vec3, sel: Option<Id>) -> Self {
        let ws = world_matrices(objs);
        let picked = sel.map(|s| subtree(objs, s)).unwrap_or_default();
        let mut f = Frame { view, proj, eye: view.inverse().w_axis.truncate(), focus, items: vec![], sun: None, lamps: vec![], dots: vec![], bones: vec![], env: env.clone(), grid: false };
        let find = |n: &str| mats.iter().find(|m| m.name == n).cloned().unwrap_or_default();
        for (o, (m, active)) in objs.iter().zip(ws) {
            if !active {
                continue;
            }
            let outline = picked.contains(&o.id);
            let dir = m.transform_vector3(Vec3::NEG_Z).normalize_or_zero();
            for c in &o.comps {
                match c {
                    Comp::Mesh(r) if r.mesh.starts_with("model:") => f.model(o, r, m, (!r.material.is_empty()).then(|| find(&r.material)), outline),
                    Comp::Mesh(r) => f.items.push(Item { id: o.id, mesh: r.mesh.clone(), model: m, mat: find(&r.material), tint: r.tint, shadow: r.shadows, outline, bones: -1 }),
                    Comp::Terrain(t) => f.items.push(Item { id: o.id, mesh: t.mesh_key(), model: m, mat: find(&t.material), tint: [1.0; 3], shadow: true, outline: false, bones: -1 }),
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
    /// Adds every part of an imported model, in the pose its animation has right now.
    fn model(&mut self, o: &Object, r: &MeshRenderer, world: Mat4, mat: Option<Material>, outline: bool) {
        let Some((name, m)) = assets::model_key(&r.mesh).and_then(|k| Some((k.0, assets::model(k.0)?))) else { return };
        let pose = match crate::comp!(o, Motion) {
            Some(a) => m.pose(&a.clip, a.time, a.looped),
            None => m.rest(),
        };
        let at = m.globals(&pose);
        for (n, g) in m.nodes.iter().zip(&at) {
            for &p in &n.parts {
                let part = &m.parts[p];
                let skin = n.skin.filter(|_| !part.mesh.joints.is_empty());
                let bones = skin.map_or(-1, |s| {
                    let start = self.bones.len() as i32;
                    self.bones.extend(m.joints(s, &at));
                    start
                });
                let mat = mat.clone().or_else(|| m.mats.get(part.mat).cloned()).unwrap_or_default();
                // Joints already know where the nodes are.
                let model = if bones < 0 { world * *g } else { world };
                self.items.push(Item { id: o.id, mesh: format!("model:{name}/{p}"), model, mat, tint: r.tint, shadow: r.shadows, outline, bones });
            }
        }
    }
}

/// Moves a point with up to four joints, whose matrices are the texels of a picture.
const SKIN: &str = r#"
layout(location=0) in vec3 a_pos; layout(location=1) in vec3 a_nrm; layout(location=2) in vec2 a_uv; layout(location=3) in vec4 a_col; layout(location=4) in vec4 a_jnt; layout(location=5) in vec4 a_wgt;
uniform highp sampler2D u_bones; uniform int u_bone;
mat4 bone(float j){ int i=(u_bone+int(j+0.5))*4; ivec2 p=ivec2(i%256,i/256); return mat4(texelFetch(u_bones,p,0),texelFetch(u_bones,p+ivec2(1,0),0),texelFetch(u_bones,p+ivec2(2,0),0),texelFetch(u_bones,p+ivec2(3,0),0)); }
mat4 skin(){ if(u_bone<0) return mat4(1.0); return bone(a_jnt.x)*a_wgt.x+bone(a_jnt.y)*a_wgt.y+bone(a_jnt.z)*a_wgt.z+bone(a_jnt.w)*a_wgt.w; }
"#;
const VS: &str = r#"
uniform mat4 u_vp, u_model, u_shadow; uniform vec3 u_scale; uniform vec2 u_px; uniform float u_outline; uniform int u_part;
out vec3 v_pos, v_nrm, v_lp, v_ln; out vec4 v_sh, v_col; out vec2 v_uv;
void main(){
  mat4 sk=skin(); vec3 pos=(sk*vec4(a_pos,1.0)).xyz, nrm=mat3(sk)*a_nrm; v_uv=a_uv; v_col=a_col;
  vec4 w = u_model*vec4(pos,1.0); v_pos=w.xyz; v_lp=pos*u_scale; v_ln=nrm;
  v_nrm = mat3(u_model)*(nrm/max(u_scale*u_scale,vec3(1e-6)));
  v_sh = u_shadow*vec4(w.xyz+normalize(v_nrm)*0.03,1.0);
  gl_Position = u_vp*w;
  if(u_outline>0.0){ vec4 c=u_vp*(u_model*vec4(pos+normalize(u_bone<0&&u_part==0?pos+nrm*0.01:nrm+1e-5)*0.1/u_scale,1.0));
    vec2 d=c.xy/c.w-gl_Position.xy/gl_Position.w; gl_Position.xy += normalize(d+1e-6)*u_px*u_outline*gl_Position.w; }
}"#;
const FS: &str = r#"
in vec3 v_pos, v_nrm, v_lp, v_ln; in vec4 v_sh, v_col; in vec2 v_uv; out vec4 o;
uniform sampler2D u_t0,u_t1,u_t2,u_t3; uniform ivec4 u_maps; uniform vec3 u_glow; uniform vec4 u_see;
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
  vec2 uv=v_uv*u_tile; vec4 tx=texture(u_t0,uv);
  float al=u_see.x*v_col.a*tx.a; if(al<u_see.y) discard; if(u_see.z<0.5) al=1.;
  vec3 alb=surf(pow(u_color,vec3(2.2)))*v_col.rgb*pow(tx.rgb,vec3(2.2)), glow=(u_glow+alb*u_mat.z*3.)*pow(texture(u_t3,uv).rgb,vec3(2.2));
  if(u_see.w>0.5){ o=vec4(pow(clamp(alb+glow,0.,1.),vec3(1./2.2))*al,al); return; }
  if(u_maps.y==1){ vec3 q=texture(u_t1,uv).xyz*2.-1.; q.y=-q.y; vec3 a=dFdx(v_pos), b=dFdy(v_pos); vec2 s=dFdx(uv), t=dFdy(uv);
    vec3 bp=cross(b,N), ap=cross(N,a), T=bp*s.x+ap*t.x, B=bp*s.y+ap*t.y; float m=max(dot(T,T),dot(B,B)); if(m>0.) N=normalize((T*q.x+B*q.y)*inversesqrt(m)*(gl_FrontFacing?1.:-1.)+N*q.z); }
  vec3 mr=u_maps.z==1?texture(u_t2,uv).rgb:vec3(1.); float metal=u_mat.x*mr.b, r=clamp((1.-u_mat.y)*mr.g,0.06,1.); vec3 f0=mix(vec3(0.04),alb,metal); vec3 dif=alb*(1.-metal);
  float s=1.; if(u_shon==1){ vec3 q=v_sh.xyz/v_sh.w*0.5+0.5; if(all(greaterThan(q,vec3(0.)))&&all(lessThan(q,vec3(1.)))){ s=0.; float t=1./2048.; for(int y=-1;y<=1;y++) for(int x=-1;x<=1;x++) s+=texture(u_map,vec3(q.xy+vec2(x,y)*t,q.z-0.0008)); s/=9.; } }
  vec3 c=lit(N,V,-u_sund,dif,f0,r)*u_sunc*1.9*s;
  for(int i=0;i<u_nl;i++){ vec3 l=u_lp[i].xyz-v_pos; float d=length(l); l/=d; float at=clamp(1.-pow(d/u_lp[i].w,4.),0.,1.); at=at*at*4./(d*d+1.); if(u_lc[i].w>-1.5) at*=smoothstep(u_lc[i].w,mix(u_lc[i].w,1.,0.35),dot(-l,u_ld[i])); c+=lit(N,V,l,dif,f0,r)*u_lc[i].rgb*at; }
  vec3 amb=mix(skyc(vec3(0,-1,0)),skyc(vec3(0,1,0))*0.5+skyc(vec3(1,0.02,0))*0.5,N.y*0.5+0.5);
  vec3 R=reflect(-V,N); vec3 fr=f0+(max(vec3(1.-r),f0)-f0)*pow(1.-max(dot(N,V),0.),5.);
  c+=(dif*amb*0.8+fr*mix(skyc(R),amb,r)*(1.-r*0.6))*u_amb; c+=glow;
  float fg=1.-exp(-pow(length(u_eye-v_pos)*u_fog*0.02,1.5)); c=mix(c,skyc(vec3(1,0.02,0)),fg);
  c=c*(2.51*c+.03)/(c*(2.43*c+.59)+.14); o=vec4(pow(clamp(c,0.,1.),vec3(1./2.2))*al,al);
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
const SH_VS: &str = "uniform mat4 u_vp,u_model; out vec2 v_uv; void main(){ v_uv=a_uv; gl_Position=u_vp*u_model*skin()*vec4(a_pos,1.0); }";
const SH_FS: &str = "in vec2 v_uv; uniform sampler2D u_t0; uniform vec2 u_cut; void main(){ if(u_cut.x>0.0&&texture(u_t0,v_uv*u_cut.y).a<u_cut.x) discard; }";

struct Prog {
    p: glow::Program,
    loc: HashMap<String, Option<glow::UniformLocation>>,
}
impl Prog {
    fn new(gl: &glow::Context, vs: &str, fs: &str) -> Self {
        unsafe {
            let head = if gl.version().is_embedded || cfg!(any(target_arch = "wasm32", target_os = "android")) {
                "#version 300 es\nprecision highp float; precision highp int; precision highp sampler2D;\n"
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
    /// Pictures on the graphics chip; None for ones that cannot be read.
    images: HashMap<String, Option<glow::Texture>>,
    white: glow::Texture,
    bones: glow::Texture,
    /// The state of the asset store that meshes and images belong to.
    rev: u64,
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
            let white = gl.create_texture().expect("texture");
            gl.bind_texture(glow::TEXTURE_2D, Some(white));
            gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA as i32, 1, 1, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(Some(&[255; 4])));
            let bones = gl.create_texture().expect("texture");
            gl.bind_texture(glow::TEXTURE_2D, Some(bones));
            gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA32F as i32, 1, 1, 0, glow::RGBA, glow::FLOAT, glow::PixelUnpackData::Slice(Some(&[0; 16])));
            for t in [white, bones] {
                gl.bind_texture(glow::TEXTURE_2D, Some(t));
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::NEAREST as i32);
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::NEAREST as i32);
            }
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
                main: Prog::new(gl, &format!("{SKIN}{VS}"), FS),
                sky: Prog::new(gl, SKY_VS, SKY_FS),
                grid: Prog::new(gl, GRID_VS, GRID_FS),
                dots: Prog::new(gl, DOT_VS, DOT_FS),
                shadow: Prog::new(gl, &format!("{SKIN}{SH_VS}"), SH_FS),
                empty: gl.create_vertex_array().expect("vao"),
                dot_vao,
                dot_vbo,
                fbo,
                screen,
                map,
                meshes: HashMap::new(),
                images: HashMap::new(),
                white,
                bones,
                rev: 0,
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
            // Imported models are kept in memory; the rest is quick to make again.
            let m = if key.starts_with("model:") { assets::mesh(key) } else { std::sync::Arc::new(mesh::build(key)) };
            let (col, skin) = (!m.col.is_empty(), !m.joints.is_empty());
            let wide = 8 + if col { 4 } else { 0 } + if skin { 8 } else { 0 };
            let mut data: Vec<f32> = Vec::with_capacity(m.pos.len() * wide);
            for (i, (p, n)) in m.pos.iter().zip(&m.nrm).enumerate() {
                data.extend(p.to_array());
                data.extend(n.to_array());
                data.extend(m.uv.get(i).copied().unwrap_or_else(|| mesh::flat_uv(*p, *n)).to_array());
                if col {
                    data.extend(m.col[i]);
                }
                if skin {
                    data.extend(m.joints[i].map(f32::from));
                    data.extend(m.weights[i]);
                }
            }
            let vao = gl.create_vertex_array().expect("vao");
            let b = [gl.create_buffer().expect("vbo"), gl.create_buffer().expect("ibo")];
            gl.bind_vertex_array(Some(vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(b[0]));
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes(&data), glow::STATIC_DRAW);
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(b[1]));
            gl.buffer_data_u8_slice(glow::ELEMENT_ARRAY_BUFFER, bytes(&m.idx), glow::STATIC_DRAW);
            let mut off = 0;
            for (i, n, on) in [(0, 3, true), (1, 3, true), (2, 2, true), (3, 4, col), (4, 4, skin), (5, 4, skin)] {
                if on {
                    gl.enable_vertex_attrib_array(i);
                    gl.vertex_attrib_pointer_f32(i, n, glow::FLOAT, false, wide as i32 * 4, off);
                    off += n * 4;
                }
            }
            gl.bind_vertex_array(None);
            self.meshes.insert(key.into(), (vao, b, m.idx.len() as i32));
            (vao, m.idx.len() as i32)
        }
    }

    /// Puts a picture on the graphics chip once, and finds it again later.
    fn image(&mut self, gl: &glow::Context, key: &str) -> Option<glow::Texture> {
        if key.is_empty() {
            return None;
        }
        if let Some(t) = self.images.get(key) {
            return *t;
        }
        let t = assets::picture(key).map(|p| unsafe {
            let t = gl.create_texture().expect("texture");
            gl.bind_texture(glow::TEXTURE_2D, Some(t));
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA as i32, p.size[0] as i32, p.size[1] as i32, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(Some(&p.rgba)));
            gl.generate_mipmap(glow::TEXTURE_2D);
            for (k, v) in [(glow::TEXTURE_MIN_FILTER, glow::LINEAR_MIPMAP_LINEAR), (glow::TEXTURE_MAG_FILTER, glow::LINEAR), (glow::TEXTURE_WRAP_S, glow::REPEAT), (glow::TEXTURE_WRAP_T, glow::REPEAT)] {
                gl.tex_parameter_i32(glow::TEXTURE_2D, k, v as i32);
            }
            t
        });
        self.images.insert(key.into(), t);
        t
    }
    /// Drops copies of files that were replaced or belong to another project.
    fn renew(&mut self, gl: &glow::Context) {
        let rev = assets::revision();
        if std::mem::replace(&mut self.rev, rev) == rev {
            return;
        }
        unsafe {
            self.meshes.retain(|k, (v, b, _)| {
                let old = k.starts_with("model:");
                if old {
                    gl.delete_vertex_array(*v);
                    b.iter().for_each(|b| gl.delete_buffer(*b));
                }
                !old
            });
            self.images.drain().filter_map(|t| t.1).for_each(|t| gl.delete_texture(t));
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
        self.renew(gl);
        unsafe { gl.active_texture(glow::TEXTURE1) };
        let meshes: Vec<_> = f.items.iter().map(|i| self.mesh(gl, &i.mesh)).collect();
        let maps: Vec<[Option<glow::Texture>; 4]> = f.items.iter().map(|i| [&i.mat.image, &i.mat.normal_map, &i.mat.metal_map, &i.mat.glow_map].map(|k| self.image(gl, k))).collect();
        let (white, bones) = (self.white, self.bones);
        if !f.bones.is_empty() {
            // Four texels per matrix, 64 matrices per row.
            let mut v: Vec<f32> = f.bones.iter().flat_map(|m| m.to_cols_array()).collect();
            let rows = f.bones.len().div_ceil(64);
            v.resize(rows * 1024, 0.0);
            unsafe {
                gl.bind_texture(glow::TEXTURE_2D, Some(bones));
                gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA32F as i32, 256, rows as i32, 0, glow::RGBA, glow::FLOAT, glow::PixelUnpackData::Slice(Some(bytes(&v))));
            }
        }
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
                self.shadow.i(gl, "u_t0", 1);
                self.shadow.i(gl, "u_bones", 5);
                gl.active_texture(glow::TEXTURE5);
                gl.bind_texture(glow::TEXTURE_2D, Some(bones));
                gl.active_texture(glow::TEXTURE1);
                for ((i, (vao, n)), t) in f.items.iter().zip(&meshes).zip(&maps).filter(|((i, _), _)| i.shadow && !(i.mat.blend && i.mat.opacity < 0.5)) {
                    gl.bind_texture(glow::TEXTURE_2D, Some(t[0].unwrap_or(white)));
                    let cut = self.shadow.at(gl, "u_cut");
                    gl.uniform_2_f32(cut.as_ref(), if i.mat.blend { 0.5 } else { i.mat.cutoff }, i.mat.tiling);
                    self.shadow.i(gl, "u_bone", i.bones);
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
            gl.active_texture(glow::TEXTURE5);
            gl.bind_texture(glow::TEXTURE_2D, Some(bones));
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.map));
            // Meshes without colours are white.
            gl.vertex_attrib_4_f32(3, 1.0, 1.0, 1.0, 1.0);

            // What is behind has to be there before see-through things cover it, so those come last, far ones first.
            let mut clear: Vec<usize> = (0..f.items.len()).filter(|i| f.items[*i].mat.blend).collect();
            let far = |i: usize| (f.items[i].model.w_axis.truncate() - f.eye).length_squared();
            clear.sort_by(|a, b| far(*b).total_cmp(&far(*a)));
            let solid: Vec<usize> = (0..f.items.len()).filter(|i| !f.items[*i].mat.blend).collect();
            let outlined: Vec<usize> = (0..f.items.len()).filter(|i| f.items[*i].outline).collect();

            let p = &mut self.main;
            gl.use_program(Some(p.p));
            for (i, n) in ["u_t0", "u_t1", "u_t2", "u_t3", "u_bones"].into_iter().enumerate() {
                p.i(gl, n, i as i32 + 1);
            }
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
            let draw = |p: &mut Prog, list: &[usize]| {
                for &k in list {
                    let (i, (vao, n), t) = (&f.items[k], meshes[k], maps[k]);
                    for (u, t) in t.iter().enumerate() {
                        gl.active_texture(glow::TEXTURE1 + u as u32);
                        gl.bind_texture(glow::TEXTURE_2D, Some(t.unwrap_or(white)));
                    }
                    let m = &i.mat;
                    let maps = p.at(gl, "u_maps");
                    gl.uniform_4_i32(maps.as_ref(), t[0].is_some() as i32, t[1].is_some() as i32, t[2].is_some() as i32, t[3].is_some() as i32);
                    p.m4(gl, "u_model", i.model);
                    p.v3(gl, "u_scale", i.model.to_scale_rotation_translation().0.abs().max(Vec3::splat(1e-4)));
                    p.i(gl, "u_bone", i.bones);
                    p.i(gl, "u_part", i.mesh.starts_with("model:") as i32);
                    p.v3(gl, "u_color", [m.color[0] * i.tint[0], m.color[1] * i.tint[1], m.color[2] * i.tint[2]]);
                    p.v4(gl, "u_mat", [m.metallic, m.smoothness, m.emission, 0.0]);
                    p.v4(gl, "u_see", [m.opacity, m.cutoff, m.blend as i32 as f32, m.unlit as i32 as f32]);
                    p.v3(gl, "u_glow", m.glow);
                    p.i(gl, "u_tex", m.texture as i32);
                    p.f(gl, "u_tile", m.tiling);
                    gl.bind_vertex_array(Some(vao));
                    gl.draw_elements(glow::TRIANGLES, n, glow::UNSIGNED_INT, 0);
                }
            };
            p.f(gl, "u_outline", 0.0);
            draw(p, &solid);
            p.f(gl, "u_outline", 3.0 * (vp[3] as f32 / 700.0).max(1.0));
            gl.enable(glow::CULL_FACE);
            gl.cull_face(glow::FRONT);
            draw(p, &outlined);
            gl.disable(glow::CULL_FACE);
            p.f(gl, "u_outline", 0.0);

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
            if !clear.is_empty() {
                gl.use_program(Some(self.main.p));
                draw(&mut self.main, &clear);
                gl.bind_vertex_array(Some(self.empty));
            }
            gl.active_texture(glow::TEXTURE0);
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
