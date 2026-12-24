// Vidro líquido.
//
// A curva da borda (smoothstep elevado a 1.6, desvio de 0.6 da faixa), a separação de cores por canal
// e o contorno desigual, forte em cima à esquerda, vêm de refraction.js e tokens.css do projeto
// github.com/xenitV1/liquid-glass-skill (licença MIT, (c) 2026 Xenit). Ver CREDITOS.md.
// Aqui a imagem entortada é a tela de verdade atrás da ilha, capturada ao vivo.

// ---------- interface (malhas do egui) ----------

cbuffer Ui : register(b0) { float2 uUi; float2 _u; };
struct UiIn  { float2 pos : POSITION; float2 uv : TEXCOORD; float4 col : COLOR; };
struct UiOut { float4 pos : SV_Position; float2 uv : TEXCOORD; float4 col : COLOR; };
Texture2D    tA : register(t0);
Texture2D    tB : register(t1);
Texture2D    tC : register(t2);
SamplerState sL : register(s0);

UiOut VsUi(UiIn i) {
    UiOut o;
    o.pos = float4(i.pos.x / uUi.x * 2 - 1, 1 - i.pos.y / uUi.y * 2, 0, 1);
    o.uv = i.uv;
    o.col = i.col;
    return o;
}
float4 PsUi(UiOut i) : SV_Target { return i.col * tA.Sample(sL, i.uv); }

// ---------- desfoque ----------

cbuffer Blur : register(b2) { float2 uTexel; float uMix; float _b; };
struct Quad { float4 pos : SV_Position; float2 uv : TEXCOORD; };

Quad VsFull(uint id : SV_VertexID) {
    Quad o;
    o.uv = float2((id << 1) & 2, id & 2);
    o.pos = float4(o.uv * float2(2, -2) + float2(-1, 1), 0, 1);
    return o;
}
float3 A(float2 uv, float x, float y) { return tA.SampleLevel(sL, uv + float2(x, y) * uTexel, 0).rgb; }

// Reduz à metade com 13 amostras, para o desfoque não tremer quando o fundo se mexe
float4 PsDown(Quad i) : SV_Target {
    float2 u = i.uv;
    float3 c = A(u, 0, 0) * 0.125;
    c += (A(u, -2, -2) + A(u, 2, -2) + A(u, -2, 2) + A(u, 2, 2)) * 0.03125;
    c += (A(u, 0, -2) + A(u, -2, 0) + A(u, 2, 0) + A(u, 0, 2)) * 0.0625;
    c += (A(u, -1, -1) + A(u, 1, -1) + A(u, -1, 1) + A(u, 1, 1)) * 0.125;
    return float4(c, 1);
}
// Volta ao tamanho maior com um filtro de tenda; uMix diz quanto do desfocado entra neste nível
float4 PsUp(Quad i) : SV_Target {
    float2 u = i.uv;
    float3 c = A(u, 0, 0) * 4;
    c += (A(u, 0, -1) + A(u, -1, 0) + A(u, 1, 0) + A(u, 0, 1)) * 2;
    c += A(u, -1, -1) + A(u, 1, -1) + A(u, -1, 1) + A(u, 1, 1);
    return float4(lerp(tB.SampleLevel(sL, u, 0).rgb, c / 16, uMix), 1);
}

// ---------- vidro ----------

cbuffer Frame : register(b0) {
    float2 uScreen; float uTime; float uPpp;
    float2 uMouse; float uMouseOn; float uBack;   // uBack: 1 quando existe imagem do fundo
    float4 uRipple[4];                            // x, y, idade em segundos, força
};
cbuffer Pane : register(b1) {
    float4 uQuad;                  // área pintada: x, y, largura, altura (px)
    float4 uBox;                   // centro e metade do tamanho (px)
    float4 uGeom;                  // raio, orelha, preso ao topo (0/1), tipo (0 ilha, 1 gota)
    float4 uBub0; float4 uBub1;    // bolhas que se soltam da ilha
    float4 uBubR;                  // raio 0, raio 1, fusão, quantidade
    float4 uTint; float4 uTint2;   // cor em cima e embaixo; a = quanto cobre o fundo
    float4 uOptic;                 // largura da borda, desvio, separação de cores, nitidez na borda
    float4 uLook;                  // saturação, escurecer fundo claro, contorno, brilho de cima
    float4 uFx;                    // película, aurora, sombra, opacidade
    float4 uGlow0; float4 uGlow1; float4 uGlow2;
    float4 uDrop;                  // ilha: alcance da sombra (px); gota: véu. Depois: quanto mostra do fundo, ondulação líquida, luz (1) ou escuro (0)
    float4 uFill;                  // cor de destaque da gota; a = força
};
struct PaneV { float4 pos : SV_Position; };

PaneV VsPane(uint id : SV_VertexID) {
    PaneV o;
    float2 p = uQuad.xy + uQuad.zw * float2(id & 1, id >> 1);
    o.pos = float4(p.x / uScreen.x * 2 - 1, 1 - p.y / uScreen.y * 2, 0, 1);
    return o;
}

static const float3 LUMA = float3(0.299, 0.587, 0.114);

float rbox(float2 p, float4 b, float r) {
    r = min(r, min(b.z, b.w));
    float2 q = abs(p - b.xy) - (b.zw - r);
    return length(max(q, 0)) + min(max(q.x, q.y), 0) - r;
}
// União com filete redondo: é o que faz duas formas se juntarem como gotas
float join(float a, float b, float r) {
    r = max(r, 0.001);
    float2 u = max(float2(r - a, r - b), 0);
    return max(r, min(a, b)) - length(u);
}
float blobs(float2 p) {
    float d = rbox(p, uBox, uGeom.x);
    if (uBubR.w > 0.5) d = join(d, rbox(p, uBub0, uBubR.x), uBubR.z);
    if (uBubR.w > 1.5) d = join(d, rbox(p, uBub1, uBubR.y), uBubR.z);
    return d;
}
float shape(float2 p) {
    float d = blobs(p);
    return uGeom.z > 0.5 ? join(d, p.y, uGeom.y) : d;
}

// Número "sorteado" de 0 a 1, sempre o mesmo para o mesmo ponto: embaralha os bits das coordenadas
float hash(float2 p) {
    uint2 k = asuint(p);
    uint n = k.x * 0x9E3779B1u ^ (k.y + 0x6A09E667u) * 0xB7E15163u;
    n = (n ^ (n >> 15)) * 0x3243F6A9u;
    n = (n ^ (n >> 13)) * 0x5A827999u;
    return ((n ^ (n >> 16)) >> 8) / 16777216.0;
}
float noise(float2 p) {
    float2 i = floor(p), f = frac(p), u = f * f * (3 - 2 * f);
    return lerp(lerp(hash(i), hash(i + float2(1, 0)), u.x),
                lerp(hash(i + float2(0, 1)), hash(i + float2(1, 1)), u.x), u.y);
}
float flowField(float2 p) {
    float2 w = float2(noise(p * 0.9 + uTime * 0.11), noise(p * 0.9 - uTime * 0.09 + 7.3));
    return noise(p + w * 2.2 + float2(uTime * 0.05, 0)) * 0.7 + noise(p * 2.1 - w * 1.4) * 0.3;
}
float3 film(float x) { return 0.5 + 0.5 * cos(6.28318 * (x + float3(0, 0.33, 0.67))); }

// tA: fundo nítido, tB: fundo desfocado, tC: fundo muito desfocado (luz ambiente)
float3 behind(float2 p, float clear) {
    float2 uv = p / uScreen;
    float3 soft = tB.SampleLevel(sL, uv, 0).rgb;
    return clear > 0.001 ? lerp(soft, tA.SampleLevel(sL, uv, 0).rgb, clear) : soft;
}

float2 ripples(float2 p, out float glint) {
    float2 o = 0;
    glint = 0;
    [unroll] for (int i = 0; i < 4; i++) {
        float4 r = uRipple[i];
        if (r.w > 0) {
            float2 v = p - r.xy;
            float len = max(length(v), 1e-3);
            float x = (len - r.z * 560 * uPpp) / (30 * uPpp);
            float env = exp(-x * x) * exp(-r.z * 3.4) * r.w;
            o += v / len * sin(x * 3.1) * env * 10 * uPpp;
            glint += cos(x * 3.1) * env;
        }
    }
    return o;
}

float4 PsPane(PaneV v) : SV_Target {
    float2 p = v.pos.xy;
    bool drop = uGeom.w > 0.5;
    float d = shape(p);

    // Sombra macia, só das formas (a borda da tela não projeta sombra)
    float shade = 0;
    if (uFx.z > 0 && d > -1.5) {
        // (1 - t)^3 chega a zero já deitada: a sombra some antes do fim da janela, sem degrau
        float out_ = max(blobs(p - float2(0, 2.5 * uPpp)), 0);
        float far = 1 - saturate(out_ / uDrop.x), close = 1 - saturate(out_ / (uDrop.x * 0.32));
        shade = uFx.z * (0.72 * far * far * far + 0.28 * close * close * close);
        // Pontilhado menor que um nível de cor, para o degradê não formar faixas
        if (shade > 0) shade = max(shade + (hash(p) - 0.5) / 255, 0);
    }
    float cover = saturate(0.5 - d);
    if (cover <= 0) return float4(0, 0, 0, shade) * uFx.w;

    // Normal da borda e altura da lente
    float2 g = float2(shape(p + float2(1, 0)) - shape(p - float2(1, 0)),
                      shape(p + float2(0, 1)) - shape(p - float2(0, 1)));
    float2 n = g / max(length(g), 1e-3);
    float inside = max(-d, 0);
    float t = saturate(1 - inside / max(uOptic.x, 0.01));
    float m = pow(max(t * t * (3 - 2 * t), 0), 1.6);

    float glint;
    float2 wave = ripples(p, glint);
    if (uDrop.z > 0) {                              // vidro que ondula devagar, como líquido
        float2 q = p / (150 * uPpp);
        float f0 = flowField(q), e = 0.06;
        float2 dn = float2(flowField(q + float2(e, 0)) - f0, flowField(q + float2(0, e)) - f0) / e;
        wave += dn * uDrop.z * 26 * uPpp;
        glint += dot(dn, float2(-0.6, -0.8)) * uDrop.z * 0.9;
    }
    float2 off = -n * m * uOptic.y + wave;

    float top = max(uBox.y - uBox.w, 0), down = saturate((p.y - top) / max(uBox.y + uBox.w - top, 1));
    float4 tint = lerp(uTint, uTint2, down);
    float3 c = tint.rgb;
    float lit = 0;
    if (uBack > 0.5) {
        float k = uOptic.z;
        // Nítido só na faixa que entorta. No meio o desfoque protege o texto da ilha, e bem na
        // beirada a imagem é tão esticada que nítida viraria risco
        float clear = uOptic.w * (0.12 + 0.70 * smoothstep(0.0, 0.2, m) * (1 - smoothstep(0.3, 0.8, m)));
        c.r = behind(p + off, clear).r;
        c.g = behind(p + off * (1 - k), clear).g;
        c.b = behind(p + off * (1 - 2 * k), clear).b;
        lit = dot(tC.SampleLevel(sL, p / uScreen, 0).rgb, LUMA);
        c = max(lerp(dot(c, LUMA).xxx, c, uLook.x), 0);
        // Fundo claro: escurece (tema escuro) ou clareia o que for escuro (tema claro)
        if (uDrop.w < 0.5) c *= 1 - uLook.y * smoothstep(0.18, 0.85, lit);
        else c = lerp(c, 1, uLook.y * smoothstep(0.85, 0.15, lit));
        c = lerp(c, tint.rgb, tint.a);
    }

    // Aurora: manchas de cor que passeiam dentro do vidro
    if (uFx.y > 0) {
        float2 q = (p - float2(uBox.x, 0)) / (uBox.z * 2);
        float T = uTime * 0.22;
        float3 a = uGlow0.rgb * exp(-dot(q - float2(-0.30 + 0.16 * sin(T), 0.10 + 0.08 * cos(T * 1.3)), q - float2(-0.30 + 0.16 * sin(T), 0.10 + 0.08 * cos(T * 1.3))) * 16);
        a += uGlow1.rgb * exp(-dot(q - float2(0.26 + 0.14 * cos(T * 0.8), 0.14 + 0.10 * sin(T)), q - float2(0.26 + 0.14 * cos(T * 0.8), 0.14 + 0.10 * sin(T))) * 14);
        a += uGlow2.rgb * exp(-dot(q - float2(0.05 + 0.20 * sin(T * 0.6 + 2), 0.34 + 0.06 * cos(T * 0.9)), q - float2(0.05 + 0.20 * sin(T * 0.6 + 2), 0.34 + 0.06 * cos(T * 0.9))) * 18);
        c = 1 - (1 - c) * (1 - a * uFx.y);
    }
    // Película furta-cor, como óleo na água: mais forte perto da borda
    if (uFx.x > 0) {
        float ph = flowField(p / (210 * uPpp)) * 1.7 + dot(n, float2(0.35, 0.2)) * m + uTime * 0.02;
        float3 f = film(ph);
        c = lerp(c, 1 - (1 - c) * (1 - f * 0.55), uFx.x * (0.30 + 0.70 * m));
    }

    // Luz: vem de cima à esquerda e vira um pouco para o mouse
    float2 L = float2(-0.64, -0.77);
    float2 toMouse = uMouse - p;
    float near = exp(-dot(toMouse, toMouse) / (12000 * uPpp * uPpp)) * uMouseOn;
    L = normalize(lerp(L, toMouse / max(length(toMouse), 1), near * 0.7));
    float a1 = saturate(dot(n, L)), a2 = saturate(-dot(n, L));
    float ring = saturate(1 - abs(inside - 0.55 * uPpp) / (0.95 * uPpp));
    float rim = (0.10 + 0.62 * pow(a1, 1.5) + 0.30 * a2 * a2 + near * 0.35) * uLook.z;
    float glow = exp(-inside / (5.5 * uPpp)) * (0.05 + 0.16 * a1 + 0.05 * a2) * uLook.z;
    float sheen = uLook.w * lerp(1, 0.2, saturate(down / 0.34)) * saturate(1 - (down - 0.34) / 0.28);
    // Embaixo do contorno, uma linha escura fininha dá a espessura do vidro
    float groove = saturate(1 - abs(inside - 2.1 * uPpp) / (1.1 * uPpp)) * 0.16 * uLook.z * (1 - a1);
    float light = ring * rim + glow + sheen + max(glint, 0) * 0.16 + near * 0.045 * uLook.z;

    if (drop) {
        // Gota: pouca cor própria. Mostra um pouco do fundo entortado e um véu claro
        float see = uBack > 0.5 ? uDrop.y : 0;
        float3 veil = lerp(1, uFill.rgb, step(0.001, uFill.a));
        float va = max(uDrop.x, uFill.a);
        float a = see + va * (1 - see);
        float3 col = c * see * (1 - va) + veil * va;
        float lens = 0.10 * saturate(1 - down * 1.6) + 0.05 * saturate(down * 2 - 1.2);
        light = ring * rim + glow * 0.8 + lens * uLook.z + near * 0.05;
        light = saturate(light);
        col = col + light * (1 - col);
        a = a + light * (1 - a);
        return float4(col, a) * cover * uFx.w;
    }

    c *= 1 - groove;
    c = c + saturate(light) * (1 - c);
    c += (hash(p + frac(uTime)) - 0.5) / 255;       // quebra as faixas de cor dos degradês
    float4 glass = float4(saturate(c), 1) * cover;
    return (glass + float4(0, 0, 0, shade) * (1 - cover)) * uFx.w;
}
