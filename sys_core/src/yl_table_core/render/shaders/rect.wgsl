// 控件与背景共用一次实例绘制。局部坐标以行高为单位，按钮与 Rust 命中区域等宽。
struct Output {
    @builtin(position) position: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) local: vec2<f32>,
    @location(2) control: vec4<f32>,
    @location(3) clip: vec4<f32>,
    @location(4) shape: vec4<f32>,
    @location(5) mark: vec4<f32>,
    @location(6) line: vec4<f32>,
    @location(7) arrows: vec2<f32>,
    @location(8) outer:vec2<f32>,
    @location(9) center:vec2<f32>,
    @location(10) endColor:vec4<f32>,
    @location(11) area:vec4<f32>,
    @location(12) paint:vec4<f32>,
    @location(13) tag:vec4<f32>,
    @location(14) badge:vec4<f32>,
    @location(15) picture:vec4<f32>,
}

@vertex
fn vertex(@builtin(vertex_index) i: u32,
          @location(0) rect: vec4<f32>,
          @location(1) color: vec4<f32>,
          @location(2) control: vec4<f32>, @location(3) clip: vec4<f32>, @location(4) shape: vec4<f32>,
          @location(5) mark: vec4<f32>, @location(6) line: vec4<f32>, @location(7) arrows: vec2<f32>, @location(8) outer:vec2<f32>, @location(9) center:vec2<f32>,
          @location(10) endColor:vec4<f32>,@location(11) area:vec4<f32>,@location(12) paint:vec4<f32>,
          @location(13) tag:vec4<f32>,@location(14) badge:vec4<f32>,@location(15) picture:vec4<f32>) -> Output {
    let uv = vec2<f32>(f32(i & 1u), f32(i >> 1u));
    return Output(vec4<f32>(rect.xy + uv * rect.zw, 0.0, 1.0), color, uv*control.xy,control,clip,shape,mark,line,arrows,outer,center,endColor,area,paint,tag,badge,picture);
}

@group(0) @binding(0) var icons: texture_2d_array<f32>;
@group(0) @binding(1) var iconSampler: sampler;
@group(1) @binding(0) var pictures:texture_2d_array<f32>;

fn overlay(base:vec3<f32>,uv:vec2<f32>,slot:f32)->vec3<f32>{
    let layer=i32(round(slot))-1;
    if layer<0 || layer>=i32(textureNumLayers(pictures)){return base;}
    let pixel=textureSampleLevel(pictures,iconSampler,uv,layer,0.0);
    return mix(base,pixel.rgb,pixel.a);
}

// 把左右两段折叠到同一条线段，按到线段的距离计算覆盖率，端点也保留圆滑过渡。
fn chevron(p:vec2<f32>,height:f32)->f32{
    let v=vec2<f32>(0.115, -0.095)*height;
    let q=vec2<f32>(abs(p.x),p.y-0.0475*height);
    let d=length(q-v*clamp(dot(q,v)/dot(v,v),0.0,1.0));
    return clamp(max(0.55,height*0.015)+0.5-d,0.0,1.0);
}

@fragment
fn fragment(input: Output) -> @location(0) vec4<f32> {
    if any(input.position.xy<input.clip.xy) || any(input.position.xy>=input.clip.zw) {discard;}
    let kind = u32(round(input.control.z));
    let size = input.control.xy - input.shape.z;
    if any(input.local>=size){return vec4<f32>(input.line.rgb,1.0);}
    let height = input.shape.w;
    let light = input.color.g > 0.55;
    let normal = select(vec3<f32>(0.47,0.92,0.84),vec3<f32>(0.26,0.36,0.49),light);
    let muted = input.control.w > 0.5;
    var ink = select(normal,vec3<f32>(0.61,0.66,0.73),muted);
    let x = (input.control.x-input.local.x)/height;
    let y = (input.local.y-input.center.y)/height;
    var rgb=input.color.rgb;
    // 渐变使用整张表、行、列或单格的相对坐标。先画背景，再画标签、图片和焦点边框。
    if input.endColor.a>0.5 {
        let uv=input.area.xy+input.local/input.control.xy*input.area.zw;
        let ratio=clamp(0.5+dot(uv-0.5,input.paint.xy),0.0,1.0);
        rgb=mix(rgb,input.endColor.rgb,ratio);
        if input.paint.z>0.5{rgb=overlay(rgb,uv,input.paint.z);}
    }
    if input.badge.z>0.0 && input.badge.w>0.0 {
        let halfBox=input.badge.zw*0.5;
        let radius=min(min(halfBox.x,halfBox.y),height*0.14);
        let q=abs(input.local-input.badge.xy-halfBox)-halfBox+radius;
        let d=length(max(q,vec2<f32>(0.0)))+min(max(q.x,q.y),0.0)-radius;
        rgb=mix(rgb,input.tag.rgb,1.0-smoothstep(-0.5,0.5,d));
    }
    if input.picture.z>0.0 && input.picture.w>0.0 {
        let uv=(input.local-input.picture.xy)/input.picture.zw;
        if all(uv>=vec2<f32>(0.0)) && all(uv<vec2<f32>(1.0)){rgb=overlay(rgb,uv,input.paint.w);}
    }
    // 单元格本身的留白、圆角与聚焦内框分别配置，网格线不随焦点变化。
    if any(input.outer>vec2<f32>(0.0)){
        let halfSize=size*0.5-min(input.shape.x,input.outer.x);
        let radius=min(input.outer.y,min(halfSize.x,halfSize.y));
        let delta=abs(input.local-size*0.5)-halfSize+radius;
        let d=length(max(delta,vec2<f32>(0.0)))+min(max(delta.x,delta.y),0.0)-radius;
        if d>=0.5{return vec4<f32>(1.0);}
        rgb=mix(rgb,vec3<f32>(1.0),smoothstep(-0.5,0.5,d));
    }
    // 控件边框向内收，使用圆角矩形的有符号距离。聚焦和错误都不叠加整格蒙层。
    if input.mark.a>0.0 {
        let halfSize=size*0.5-input.shape.x;
        let radius=min(input.shape.y,min(halfSize.x,halfSize.y));
        let q=abs(input.local-size*0.5)-halfSize+radius;
        let distance=length(max(q,vec2<f32>(0.0)))+min(max(q.x,q.y),0.0)-radius;
        let lineWidth=round(input.line.a*255.0);
        let edge=1.0-smoothstep(lineWidth*0.5-0.5,lineWidth*0.5+0.5,abs(distance+lineWidth*0.5));
        rgb=mix(rgb,input.mark.rgb,edge);
        if input.mark.a>0.9 && (kind==4u || kind==5u) {ink=input.mark.rgb;}
    }
    // 展开箭头按设备比例绘制，父行被格内子表撑高时图标仍保持原尺寸。
    if kind == 129u || kind == 130u {
        let p=input.local-size*0.5;
        let h=min(34.0*round(input.line.a*255.0),min(size.x,size.y)*2.5);
        rgb=mix(rgb,select(ink,input.tag.rgb,input.tag.a>0.0),chevron(select(p.yx,p,kind==130u),h));
    }else if kind == 128u {
        // 进度条使用基准行高限制厚度，调整列宽只改变轨道长度。
        let trackWidth=max(1.0,size.x-2.0*height*0.2);
        let radius=min(trackWidth*0.5,min(height*0.1,size.y*0.2));
        let dx=abs(input.local.x-size.x*0.5);
        let d=length(vec2<f32>(max(dx-trackWidth*0.5+radius,0.0),input.local.y-input.center.y))-radius;
        let fill=select(vec3<f32>(0.1,0.5,0.95),input.tag.rgb,input.tag.a>0.0);
        let track=select(vec3<f32>(0.88,0.91,0.95),fill,input.local.x-height*0.2<trackWidth*input.arrows.x);
        rgb=mix(rgb,track,1.0-smoothstep(-0.5,0.5,d));
    } else if kind == 2u || kind == 3u || kind >= 8u {
        let p = vec2<f32>((input.local.x-input.center.x)/height,y);
        // 滑块位移和轨道颜色共用同一进度，快速折返时保持连续。
        let progress = select(select(0.0,1.0,kind==3u),(f32(kind)-8.0)/119.0,kind>=8u);
        let track = mix(vec3<f32>(0.29,0.37,0.47),vec3<f32>(0.06,0.74,0.59),progress);
        let d = length(vec2<f32>(max(abs(p.x)-0.26,0.0),p.y));
        let aa = 0.75/height;
        rgb = mix(rgb,track,1.0-smoothstep(0.29-aa,0.29+aa,d));
        let knob = length(p-vec2<f32>(mix(-0.26,0.26,progress),0.0));
        rgb = mix(rgb,vec3<f32>(0.98),1.0-smoothstep(0.22-aa,0.22+aa,knob));
        if muted {rgb=mix(rgb,input.color.rgb,0.5);}
    } else if kind == 1u && x<0.7 {
        // 以单元格中线折叠纵坐标，两枚箭头共用同一像素中心和轮廓。
        let px=round(input.control.x-height*0.35);
        let local=floor(input.local)+0.5;
        let mid=local.y-input.center.y;
        let spacing=round(min(height,input.control.y)*0.25);
        let p=vec2<f32>(local.x-px,abs(mid)-spacing);
        if abs(p.x)<round(height*0.2) && abs(p.y)<spacing-height*0.04 && abs(mid)<min(height,input.control.y)*0.46-input.shape.x {rgb=mix(rgb,ink,0.08);}
        let layer=select(0,1,mid>0.0);
        if input.arrows[layer]>0.5 {
            let side=height*0.35;
            let uv=vec2<f32>(p.x,select(-p.y,p.y,mid>0.0))/side+0.5;
            if all(uv>=vec2<f32>(0.0)) && all(uv<vec2<f32>(1.0)){
                let alpha=textureSampleLevel(icons,iconSampler,uv,layer,log2(32.0/side)).r;
                rgb=mix(rgb,ink,alpha);
            }
        }else{rgb=mix(rgb,ink,chevron(p,height));}
    } else if kind == 4u && x<0.7 {
        let p=floor(input.local)+0.5-vec2<f32>(round(input.control.x-height*0.35),input.center.y);
        rgb=mix(rgb,ink,chevron(p,height));
    } else if kind == 5u && x<0.7 {
        let dx=abs(x-0.35);
        let side=max(dx,abs(y));
        if (side<0.126 && side>0.103) || (dx<0.126 && abs(y+0.047)<0.012) || (abs(dx-0.067)<0.014 && abs(y+0.118)<0.037) {rgb=ink;}
    }
    return vec4<f32>(rgb,1.0);
}
