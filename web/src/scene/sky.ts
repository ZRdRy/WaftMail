import * as THREE from "three";
import { GLSL_CALM, GLSL_NOISE, GLSL_SKY_PROFILE, shared } from "./shared";

// One full-screen triangle that paints the air: colour from the page's sky profile,
// clouds with real thickness, stars once it is dark, and the ripple of a click.

function fullScreenTriangle() {
  const geometry = new THREE.BufferGeometry();
  geometry.setAttribute("position", new THREE.BufferAttribute(new Float32Array([-1, -1, 0, 3, -1, 0, -1, 3, 0]), 3));
  return geometry;
}

const VERTEX = /* glsl */ `
  varying vec2 vUv;
  void main() {
    vUv = position.xy * 0.5 + 0.5;
    gl_Position = vec4(position.xy, 1.0, 1.0);
  }
`;

// Cloud shapes are worked out once, into a tile that repeats without a seam. Every
// frame after that only looks them up.
function bakeClouds(renderer: THREE.WebGLRenderer) {
  // Light is read from small differences in this tile, so 8 bits would show as blocks.
  const fine = renderer.extensions.has("EXT_color_buffer_float") || renderer.extensions.has("EXT_color_buffer_half_float");
  const target = new THREE.WebGLRenderTarget(1024, 1024, {
    type: fine ? THREE.HalfFloatType : THREE.UnsignedByteType,
    wrapS: THREE.RepeatWrapping,
    wrapT: THREE.RepeatWrapping,
    minFilter: THREE.LinearFilter,
    magFilter: THREE.LinearFilter,
    depthBuffer: false,
  });
  const material = new THREE.ShaderMaterial({
    depthTest: false,
    depthWrite: false,
    vertexShader: VERTEX,
    fragmentShader: /* glsl */ `
      precision highp float;
      varying vec2 vUv;
      vec2 hash22(vec2 p) {
        vec3 q = fract(vec3(p.xyx) * vec3(0.1031, 0.1030, 0.0973));
        q += dot(q, q.yzx + 33.33);
        return fract((q.xx + q.yz) * q.zy);
      }
      float puff(vec2 uv, float freq) {
        vec2 p = uv * freq;
        vec2 id = floor(p);
        vec2 f = p - id;
        float near = 9.0;
        for (int y = -1; y <= 1; y++) for (int x = -1; x <= 1; x++) {
          vec2 o = vec2(float(x), float(y));
          vec2 h = hash22(mod(id + o, freq) + freq * 1.7);
          vec2 d = o + 0.5 + (h - 0.5) * 0.86 - f;
          near = min(near, dot(d, d));
        }
        return clamp(1.0 - near, 0.0, 1.0);
      }
      float wave(vec2 uv, float freq) {
        vec2 p = uv * freq;
        vec2 i = floor(p);
        vec2 f = p - i;
        vec2 u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
        float a = hash22(mod(i, freq) + 3.1).x;
        float b = hash22(mod(i + vec2(1.0, 0.0), freq) + 3.1).x;
        float c = hash22(mod(i + vec2(0.0, 1.0), freq) + 3.1).x;
        float d = hash22(mod(i + vec2(1.0, 1.0), freq) + 3.1).x;
        return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
      }
      void main() {
        float big = puff(vUv, 5.0) * 0.68 + puff(vUv, 11.0) * 0.24 + puff(vUv, 23.0) * 0.08;
        float mid = puff(vUv, 7.0) * 0.70 + puff(vUv, 15.0) * 0.23 + puff(vUv, 31.0) * 0.07;
        float sway = wave(vUv, 3.0) * 0.55 + wave(vUv, 6.0) * 0.3 + wave(vUv, 12.0) * 0.15;
        gl_FragColor = vec4(big, mid, sway, 1.0);
      }
    `,
  });
  const scene = new THREE.Scene();
  const mesh = new THREE.Mesh(fullScreenTriangle(), material);
  mesh.frustumCulled = false;
  scene.add(mesh);
  renderer.setRenderTarget(target);
  renderer.render(scene, new THREE.Camera());
  renderer.setRenderTarget(null);
  material.dispose();
  return target.texture;
}

export function createSky(renderer: THREE.WebGLRenderer) {
  const uniforms = {
    uTime: shared.uTime,
    uScroll: shared.uScroll,
    uViewport: shared.uViewport,
    uDpr: shared.uDpr,
    uStopY: shared.uStopY,
    uStopColor: shared.uStopColor,
    uStopCount: shared.uStopCount,
    uCalm: shared.uCalm,
    uCalmCount: shared.uCalmCount,
    uPuffs: { value: bakeClouds(renderer) },
    /** Smoothed pointer, CSS px, y down. */
    uPointer: { value: new THREE.Vector2(0, 0) },
    /** Light behind the letter: document x, document y, radius, strength. */
    uGlow: { value: new THREE.Vector4(0, 0, 400, 1) },
    /** The low sun behind the phone: document x, document y, radius, strength. */
    uSun: { value: new THREE.Vector4(0, 0, 400, 0) },
    /** Click ripple: viewport x, viewport y, age in seconds. */
    uRipple: { value: new THREE.Vector3(0, 0, 99) },
    /** Document y of the nearest cloud tops, and of where the layer's underside starts. */
    uCloudEdge: { value: new THREE.Vector2(1e6, 1e6) },
    /** The envelope over cloud: screen x, screen y, half width in px, shadow strength. */
    uLetter: { value: new THREE.Vector4(0, 0, 100, 0) },
  };

  const material = new THREE.ShaderMaterial({
    uniforms,
    depthTest: false,
    depthWrite: false,
    vertexShader: VERTEX,
    fragmentShader: /* glsl */ `
      precision highp float;
      varying vec2 vUv;
      uniform float uTime;
      uniform float uScroll;
      uniform vec2 uPointer;
      uniform vec4 uGlow;
      uniform vec4 uSun;
      uniform vec3 uRipple;
      uniform vec2 uCloudEdge;
      uniform vec4 uLetter;
      uniform sampler2D uPuffs;
      ${GLSL_SKY_PROFILE}
      ${GLSL_NOISE}
      ${GLSL_CALM}

      // Thickness of the cloud at a point: rounded heaps with smaller ones on their backs.
      float heap(vec2 q) {
        vec3 a = texture2D(uPuffs, q).rgb;
        float b = texture2D(uPuffs, q * 2.63 + vec2(0.31, 0.17)).g;
        return a.r * 0.66 + b * 0.14 + a.b * 0.34;
      }

      // The same heaps with the small ones smoothed away, for cloud seen soft and close.
      float softHeap(vec2 q) {
        vec3 a = texture2D(uPuffs, q).rgb;
        float b = texture2D(uPuffs, q * 1.71 + vec2(0.31, 0.17)).g;
        return a.r * 0.56 + b * 0.16 + a.b * 0.42;
      }

      // 1 behind a block of text, fading over a wide margin so no box shows around it.
      float readingAt(vec2 px) {
        float near = 0.0;
        for (int i = 0; i < MAX_CALM; i++) {
          if (i >= uCalmCount) break;
          vec4 r = uCalm[i];
          vec2 d = max(max(r.xy - px, px - r.zw), 0.0);
          near = max(near, 1.0 - smoothstep(0.0, 1.0, length(d) / 240.0));
        }
        return near;
      }

      void main() {
        vec2 px = vec2(vUv.x, 1.0 - vUv.y) * uViewport;
        float docY = px.y + uScroll;
        vec4 sky = skyAt(docY);
        vec3 col = sky.rgb;
        float depth = sky.a;
        float clear = 1.0 - smoothstep(0.0, 0.6, depth);
        float H = uViewport.y;

        // Deeper air on the reading side, light gathering where the letter flies.
        float across = px.x / uViewport.x;
        col *= mix(0.88, 1.0, smoothstep(0.0, 0.85, across) * clear + (1.0 - clear));
        vec2 g = (vec2(px.x, docY) - uGlow.xy) / uGlow.z;
        float glow = exp(-dot(g, g) * 1.35);
        col += vec3(0.42, 0.72, 1.0) * glow * 0.38 * uGlow.w * clear;
        col += vec3(0.75, 0.9, 1.0) * exp(-dot(g, g) * 7.0) * 0.16 * uGlow.w * clear;

        // Under the clouds a low sun hangs behind the phone and warms the air around it.
        if (uSun.w > 0.0) {
          vec2 s = (vec2(px.x, docY) - uSun.xy) / uSun.z;
          float haze = exp(-dot(s, s) * 1.7) * uSun.w;
          float core = exp(-dot(s, s) * 7.5) * uSun.w;
          // Its light keeps off the words beside the phone, or above it on a narrow screen.
          float open = haze > 0.02 ? 1.0 - 0.85 * readingAt(px) : 1.0;
          col += (vec3(0.62, 0.30, 0.16) * haze * 0.42 + vec3(1.0, 0.72, 0.5) * core * 0.34) * open;
        }

        vec2 lean = uPointer / uViewport - 0.5;
        // Towards the light, in the tile's own units: up and to the right.
        const vec2 LIGHT = vec2(0.0095, -0.0125);

        // The top of the cloud layer: three banks, the far ones bluer and slower, so the
        // layer has depth as the page sinks into it.
        float edgeScreen = uCloudEdge.x - uScroll;
        float below = docY - uCloudEdge.x;
        float inside = below > 520.0 ? 1.0 : 0.0;
        if (below > -0.62 * H && below <= 520.0) {
          for (int i = 0; i < 3; i++) {
            float fi = float(i) * 0.5;
            float e = (edgeScreen - H) * mix(0.8, 1.0, fi) + H - (1.0 - fi) * 0.13 * H;
            float size = mix(1000.0, 1900.0, fi);
            vec2 q = vec2(px.x - lean.x * mix(8.0, 36.0, fi), px.y - e - lean.y * mix(4.0, 16.0, fi)) / size;
            q.x += float(i) * 0.37 + uTime * mix(0.0011, 0.0022, fi);
            q.y += float(i) * 0.29;
            float reach = mix(150.0, 250.0, fi);
            float gate = (px.y - e) / reach;
            float a = heap(q) + gate;
            float m = smoothstep(0.56, 0.56 + mix(0.12, 0.05, fi), a);
            if (m > 0.0) {
              float b = heap(q + LIGHT * mix(1.4, 1.0, fi)) + gate + LIGHT.y * mix(1.4, 1.0, fi) * size / reach;
              float lit = clamp(0.5 + (a - b - 0.07) * 4.6, 0.0, 1.0);
              float deep = smoothstep(0.56, 1.7, a);
              vec3 shade = mix(vec3(0.56, 0.75, 1.0), vec3(0.76, 0.865, 1.0), fi);
              vec3 light = mix(vec3(0.84, 0.93, 1.0), vec3(1.0), fi);
              vec3 bank = mix(shade, light, mix(lit, 0.8, deep * 0.75));
              col = mix(col, bank, m * mix(0.86, 1.0, fi));
            }
            inside = m * smoothstep(0.9, 2.0, a);
          }
        }

        // Inside the layer: heaps drifting past at two depths. They keep their shape in the
        // open and settle to an even white only where there is text to read.
        float baseDoc = uCloudEdge.y + 0.17 * H;
        if (inside > 0.003 && docY < baseDoc + 0.6 * H) {
          float quiet = readingAt(px);
          vec2 q = vec2(px.x - lean.x * 34.0, docY + uScroll * 0.12 - lean.y * 20.0) / 3600.0 + vec2(uTime * 0.0012, 0.41);
          vec3 a = texture2D(uPuffs, q).rgb;
          vec3 b = texture2D(uPuffs, q + LIGHT * 1.7).rgb;
          float lit = clamp(0.66 + (a.r - b.r) * 3.0 + (a.b - 0.5) * 0.55, 0.0, 1.0);
          vec3 c2 = mix(vec3(0.80, 0.885, 1.0), vec3(1.0), lit);
          c2 = mix(c2, vec3(0.972, 0.984, 1.0), mix(0.22, 0.88, quiet));
          vec3 air = col;
          col = mix(col, c2, docY < uCloudEdge.y ? inside : 1.0);

          // The underside, at dusk: the layer breaks up into loose clouds with blue air between
          // them. One edge across the page would read as hills. A low sun off to the right
          // warms the side that faces it.
          float baseScreen = baseDoc - uScroll;
          if (px.y > baseScreen - 0.42 * H) {
            float sun = mix(0.30, 1.0, smoothstep(0.0, 0.95, across));
            float reach = 0.46 * H;
            vec3 stack = air;
            for (int i = 0; i < 2; i++) {
              float fi = float(i);
              float e = (baseScreen - 0.5 * H) * mix(0.90, 1.0, fi) + 0.5 * H + (1.0 - fi) * 0.06 * H;
              float size = mix(1500.0, 2100.0, fi);
              float squash = mix(1.9, 1.45, fi);
              vec2 q2 = vec2(px.x - lean.x * mix(12.0, 34.0, fi), (px.y - e - lean.y * mix(6.0, 16.0, fi)) * squash) / size;
              q2 += vec2(0.13 + fi * 0.41 + uTime * mix(0.0011, 0.002, fi), 0.63 + fi * 0.31);
              float gate = (e - px.y) / reach;
              float t = softHeap(q2) + gate - 0.56;
              float m = smoothstep(0.0, mix(0.30, 0.15, fi), t);
              if (m > 0.0) {
                vec2 to = vec2(0.019, 0.011);
                float u = softHeap(q2 + to) + gate - to.y * size / (reach * squash) - 0.56;
                float lit = clamp(0.48 + (t - u) * 3.6, 0.0, 1.0);
                vec3 shade = mix(vec3(0.56, 0.67, 0.98), vec3(0.72, 0.82, 1.0), fi);
                vec3 warm = mix(vec3(1.0, 0.80, 0.78), vec3(1.0, 0.91, 0.85), fi);
                vec3 cool = vec3(0.90, 0.95, 1.0);
                vec3 bank = mix(shade, mix(cool, warm, sun), lit);
                bank = mix(bank, c2, smoothstep(0.18, 0.85, t) * mix(0.5, 1.0, fi));
                stack = mix(stack, bank, m * mix(0.45, 1.0, fi));
              }
            }
            col = stack;
          }
        }

        // The envelope rests on the cloud: without a shadow, white on white disappears.
        if (uLetter.w > 0.002) {
          vec2 p = px - uLetter.xy - vec2(-0.10, 0.24) * uLetter.z;
          p = mat2(0.9936, 0.1128, -0.1128, 0.9936) * p;
          float sd = length(max(abs(p) - vec2(0.86, 0.52) * uLetter.z, 0.0)) / uLetter.z;
          col = mix(col, vec3(0.50, 0.66, 0.96), exp(-sd * sd * 11.0) * 0.42 * uLetter.w);
        }

        // Stars come out once the air is dark enough.
        float lum = dot(col, vec3(0.2126, 0.7152, 0.0722));
        float night = 1.0 - smoothstep(0.09, 0.2, lum);
        if (night > 0.0 && docY > uCloudEdge.y) {
          vec2 sp = vec2(px.x - lean.x * 6.0, px.y + uScroll * 0.32 - lean.y * 4.0) / 44.0;
          vec2 cell = floor(sp);
          vec2 f = fract(sp);
          float h = hash21(cell);
          if (h > 0.58) {
            vec2 c = vec2(hash21(cell + 7.3), hash21(cell + 19.1)) * 0.8 + 0.1;
            float dist = length((f - c) * 44.0);
            float size = mix(0.5, 1.45, hash21(cell + 3.3));
            float tw = 0.62 + 0.38 * sin(uTime * (0.7 + 1.9 * hash21(cell + 5.5)) + h * 40.0);
            float star = 1.0 - smoothstep(size - 0.25, size + 0.75, dist);
            col += vec3(0.82, 0.9, 1.0) * star * tw * night * (0.3 + 0.7 * hash21(cell + 11.0));
          }
        }

        // A gust rings outward from a click.
        if (uRipple.z < 1.4) {
          float age = uRipple.z;
          float r = 60.0 + age * 760.0;
          float d = length(px - uRipple.xy);
          float w = 26.0 + age * 90.0;
          float ring = exp(-pow((d - r) / w, 2.0)) * pow(1.0 - age / 1.4, 2.0);
          vec3 tint = mix(vec3(0.72, 0.9, 1.0), vec3(0.55, 0.72, 1.0), depth);
          col = mix(col, tint, ring * mix(0.2, 0.3, depth));
        }

        // Interleaved gradient noise: breaks up banding without a visible pattern.
        float grain = fract(52.9829189 * fract(dot(gl_FragCoord.xy, vec2(0.06711056, 0.00583715))));
        col += (grain - 0.5) / 255.0;
        gl_FragColor = vec4(col, 1.0);
      }
    `,
  });

  const mesh = new THREE.Mesh(fullScreenTriangle(), material);
  mesh.frustumCulled = false;
  mesh.renderOrder = -1000;
  return { mesh, uniforms };
}
