// Desktop Remote — suara dua arah (dipakai halaman remote di browser & jendela panggilan di PC host).
//
// Alur rekam : mikrofon → (ubah ke 48 kHz) → isolasi suara RNNoise (+15% suara asli, peredam jeda
//              yang lembut) → filter low-pass → 16 kHz → PCM 16-bit, potongan 20 ms (640 byte).
// Alur putar : buffer jitter adaptif (80–300 ms) dengan penyesuaian kecepatan ±2%, crossfade saat
//              melompat, dan fade saat data tersendat supaya tidak terdengar "kresek".
// RNNoise (peredam bising berbasis jaringan saraf, Xiph/Jitsi, lisensi BSD/Apache-2.0) berjalan di
// dalam AudioWorklet dari /assets/rnnoise.wasm.
(function () {
  'use strict';
  const RATE = 16000;
  const FRAME = 320; // 20 ms
  const ISO_KEY = 'dr-voice-iso';

  const WORKLET = `
    // ── Pemuat RNNoise minimal (tanpa glue Emscripten) ──
    function loadRnnoise(bytes) {
      let mem;
      const inst = new WebAssembly.Instance(new WebAssembly.Module(bytes), { a: {
        a: (req) => { req >>>= 0; const cur = mem.buffer.byteLength; if (req <= cur) return 1;
                      try { mem.grow((req - cur + 65535) >>> 16); return 1; } catch (_) { return 0; } },
        b: (d, s, n) => { new Uint8Array(mem.buffer).copyWithin(d, s, s + n); },
      } });
      const ex = inst.exports;
      mem = ex.c;
      ex.d(); // konstruktor
      const state = ex.f(0);
      const ptr = ex.g(480 * 4);
      let view = new Float32Array(mem.buffer, ptr, 480);
      return {
        // frame: Float32Array(480) skala ±1, diproses di tempat. Mengembalikan peluang ada suara (0..1).
        // Tanpa alokasi per frame (alokasi di thread audio memicu GC = suara tersendat).
        process(frame) {
          if (view.buffer !== mem.buffer) view = new Float32Array(mem.buffer, ptr, 480);
          for (let i = 0; i < 480; i++) view[i] = frame[i] * 32768;
          const vad = ex.j(state, ptr, ptr);
          if (view.buffer !== mem.buffer) view = new Float32Array(mem.buffer, ptr, 480);
          for (let i = 0; i < 480; i++) frame[i] = view[i] / 32768;
          return vad;
        },
      };
    }

    // Filter low-pass (windowed-sinc) untuk turun 48 kHz → 16 kHz tanpa aliasing
    function lowpassTaps(n, cutoff) {
      const t = new Float32Array(n), m = (n - 1) / 2;
      let sum = 0;
      for (let i = 0; i < n; i++) {
        const x = i - m;
        const sinc = x === 0 ? 2 * cutoff : Math.sin(2 * Math.PI * cutoff * x) / (Math.PI * x);
        const w = 0.42 - 0.5 * Math.cos((2 * Math.PI * i) / (n - 1)) + 0.08 * Math.cos((4 * Math.PI * i) / (n - 1));
        t[i] = sinc * w; sum += t[i];
      }
      for (let i = 0; i < n; i++) t[i] /= sum;
      return t;
    }

    class DrCapture extends AudioWorkletProcessor {
      constructor(opts) {
        super();
        const o = (opts && opts.processorOptions) || {};
        this.rnn = null;
        try { if (o.wasm) this.rnn = loadRnnoise(o.wasm); } catch (e) { this.port.postMessage({ error: String(e) }); }
        this.iso = !!o.iso;
        this.muted = false;
        // ke 48 kHz
        this.step = sampleRate / 48000; this.rpos = 0; this.prev = 0;
        this.f48 = new Float32Array(480); this.n48 = 0;
        // isolasi: sisa suara asli (tertunda 1 frame, sejajar dengan keluaran RNNoise) + peredam jeda
        this.dry = new Float32Array(480); this.tmp = new Float32Array(480);
        this.gain = 1; this.hold = 0;
        // low-pass + decimasi 3:1
        this.taps = lowpassTaps(47, 7000 / 48000);
        this.hist = new Float32Array(94); this.hpos = 0; this.phase = 0; // riwayat ganda: tanpa modulo
        this.out = new Float32Array(${FRAME}); this.nOut = 0; this.peak = 0;
        this.port.onmessage = (e) => {
          if ('muted' in e.data) this.muted = !!e.data.muted;
          if ('iso' in e.data) this.iso = !!e.data.iso;
        };
        this.port.postMessage({ ready: !!this.rnn });
      }
      push48(s) {
        this.f48[this.n48++] = s;
        if (this.n48 < 480) return;
        this.n48 = 0;
        const f = this.f48;
        if (this.iso && this.rnn) {
          this.tmp.set(f);
          const vad = this.rnn.process(f);
          // 15% suara asli dicampur kembali: ucapan pelan tidak ikut terhapus & tidak terdengar "di dalam air"
          for (let i = 0; i < 480; i++) f[i] += 0.15 * this.dry[i];
          this.dry.set(this.tmp);
          // Peredam jeda yang lembut: setelah 0,5 detik tanpa ucapan, turun pelan ke -18 dB
          // (tidak pernah membisukan total, dan langsung terbuka lagi saat bicara).
          if (vad > 0.4) this.hold = 50; else if (this.hold > 0) this.hold--;
          const target = this.hold > 0 ? 1 : 0.12;
          for (let i = 0; i < 480; i++) {
            this.gain += (target - this.gain) * (target > this.gain ? 0.01 : 0.0003);
            f[i] *= this.gain;
          }
        } else {
          this.gain = 1; this.hold = 0;
        }
        for (let i = 0; i < 480; i++) this.decim(f[i]);
      }
      decim(s) {
        const n = 47;
        this.hist[this.hpos] = s;
        this.hist[this.hpos + n] = s;
        this.hpos = this.hpos + 1 === n ? 0 : this.hpos + 1;
        if (++this.phase < 3) return;
        this.phase = 0;
        let acc = 0;
        const h = this.hist, t = this.taps, p = this.hpos;
        for (let i = 0; i < n; i++) acc += t[i] * h[p + i];
        if (this.muted) acc = 0;
        const a = acc < 0 ? -acc : acc;
        if (a > this.peak) this.peak = a;
        this.out[this.nOut++] = acc;
        if (this.nOut === ${FRAME}) {
          this.port.postMessage({ frame: this.out.slice(0), level: this.peak });
          this.nOut = 0; this.peak = 0;
        }
      }
      process(inputs) {
        const ch = inputs[0] && inputs[0][0];
        if (!ch) return true;
        if (this.step === 1) { for (let i = 0; i < ch.length; i++) this.push48(ch[i]); return true; }
        for (let i = 0; i < ch.length; i++) {
          const cur = ch[i];
          while (this.rpos < 1) { this.push48(this.prev + (cur - this.prev) * this.rpos); this.rpos += this.step; }
          this.rpos -= 1;
          this.prev = cur;
        }
        return true;
      }
    }

    // ── Pemutar dengan buffer jitter adaptif ──
    // Jaringan (WebSocket lewat Cloudflare) mengirim paket tidak rata: kadang tersendat lalu datang sekaligus.
    // - Buffer awal 80 ms. Target mengikuti jeda terpanjang antar-paket yang baru terlihat (+40 ms, maks 350 ms),
    //   naik 40 ms tiap kali habis, dan turun pelan setelah jaringan stabil.
    // - Kelebihan/kekurangan kecil dikejar dengan mempercepat/memperlambat putaran ±2% (tidak terdengar),
    //   bukan dengan melompat. Kelebihan besar dilompati dengan crossfade.
    // - Saat buffer hampir habis volume turun mulus ke 0, lalu naik pelan saat data datang lagi: tanpa klik.
    class DrPlayback extends AudioWorkletProcessor {
      constructor() {
        super();
        const R = ${RATE};
        this.R = R;
        this.buf = new Float32Array(R * 4); // ring buffer 4 detik
        this.w = 0; this.r = 0;             // posisi tulis (int) & baca (pecahan), dalam sampel 16 kHz
        this.base = R / sampleRate;
        this.reset();
        this.port.onmessage = (e) => {
          if (e.data === 'reset') { this.reset(); return; }
          const d = e.data, n = this.buf.length;
          // Ukur jeda antar-paket (jaringan tersendat lalu data datang sekaligus)
          const now = currentTime;
          if (this.lastArr >= 0) {
            const gap = now - this.lastArr;
            if (gap > this.peakGap) {
              this.peakGap = gap;
              this.target = Math.max(this.target, Math.min(this.R * 0.35, this.R * (gap + 0.04)));
            }
          }
          this.lastArr = now;
          let w = this.w % n;
          for (let i = 0; i < d.length; i++) { this.buf[w] = d[i]; if (++w === n) w = 0; }
          this.w += d.length;
        };
      }
      reset() {
        const R = this.R;
        this.r = this.w;
        this.playing = false; this.fade = 0;
        this.target = R * 0.08;
        this.smooth = this.target;
        this.minAvail = Infinity; this.win = 0;
        this.xf = 0; this.r2 = 0;
        this.lastArr = -1; this.peakGap = 0;
      }
      read(pos) {
        const n = this.buf.length, i0 = Math.floor(pos), fr = pos - i0;
        const a = this.buf[i0 % n], b = this.buf[(i0 + 1) % n];
        return a + (b - a) * fr;
      }
      process(_, outputs) {
        const out = outputs[0], L = out[0], R = this.R;
        const FADE = 48;          // ±3 ms: volume turun saat sisa buffer < 3 ms
        const XF = 240;           // crossfade 5 ms saat melompat
        for (let i = 0; i < L.length; i++) {
          const avail = this.w - this.r;
          if (!this.playing) {
            if (avail < this.target) { L[i] = 0; continue; }
            this.playing = true; this.fade = 0; this.smooth = avail;
          }
          if (avail < 2) {
            // Habis: tunggu sampai buffer terisi lagi, dengan cadangan lebih besar
            this.playing = false;
            this.target = Math.min(R * 0.35, this.target + R * 0.04);
            this.minAvail = 0;
            L[i] = 0;
            continue;
          }
          // Pantau sisa buffer terendah tiap 12 detik → kurangi target sedikit jika jaringan ternyata stabil
          if (avail < this.minAvail) this.minAvail = avail;
          if (++this.win >= sampleRate * 12) {
            this.peakGap *= 0.8;
            if (this.minAvail > R * 0.08) this.target = Math.max(R * 0.08, R * (this.peakGap + 0.04), this.target - R * 0.01);
            this.minAvail = Infinity; this.win = 0;
          }
          // Tertinggal jauh (jaringan sempat macet lalu data datang sekaligus) → lompat dengan crossfade
          if (!this.xf && avail > this.target + R * 0.2) { this.xf = XF; this.r2 = this.w - this.target; }
          let s;
          if (this.xf) {
            const k = 1 - this.xf / XF;
            s = this.read(this.r) * (1 - k) + this.read(this.r2) * k;
            this.r2 += this.base;
            if (--this.xf === 0) this.r = this.r2;
            else this.r += this.base;
          } else {
            s = this.read(this.r);
            // kecepatan putar: ikuti selisih buffer dari target (dihaluskan ±0,3 detik)
            this.smooth += (avail - this.smooth) * 0.00007;
            let adj = ((this.smooth - this.target) / R) * 0.2;
            adj = adj > 0.02 ? 0.02 : adj < -0.02 ? -0.02 : adj;
            this.r += this.base * (1 + adj);
          }
          if (this.fade < 1) this.fade = Math.min(1, this.fade + 1 / 240); // fade-in ±5 ms
          const cap = avail < FADE ? avail / FADE : 1;
          L[i] = s * (this.fade < cap ? this.fade : cap);
        }
        for (let c = 1; c < out.length; c++) out[c].set(L);
        return true;
      }
    }
    registerProcessor('dr-capture', DrCapture);
    registerProcessor('dr-playback', DrPlayback);
  `;

  let wasmBytes = null;
  async function fetchWasm() {
    if (wasmBytes) return wasmBytes;
    try {
      const r = await fetch('/assets/rnnoise.wasm');
      if (r.ok) wasmBytes = await r.arrayBuffer();
    } catch (_) {}
    return wasmBytes;
  }

  class DRVoice {
    /** @param {(buf: ArrayBuffer) => void} send  kirim audio ke server */
    constructor(send) {
      this.send = send;
      this.active = false;
      this.muted = false;
      this.isolation = DRVoice.isolationPref();
      this.isolationReady = false;
      this.onLevel = null; // (0..1) level mikrofon, untuk indikator
    }

    static isolationPref() {
      try { return localStorage.getItem(ISO_KEY) !== '0'; } catch (_) { return true; }
    }

    /** Panggilan suara butuh HTTPS (atau localhost) agar browser mengizinkan mikrofon */
    static supported() {
      return !!(window.isSecureContext && navigator.mediaDevices && navigator.mediaDevices.getUserMedia && window.AudioWorkletNode);
    }

    _constraints() {
      // Saat isolasi RNNoise aktif, peredam bawaan browser dimatikan agar suara tidak "di dalam air"
      return {
        echoCancellation: true,
        noiseSuppression: !this.isolation,
        autoGainControl: true,
        voiceIsolation: this.isolation,
        channelCount: 1,
      };
    }

    /** Minta izin mikrofon & siapkan audio. Sebaiknya dipanggil dari klik pengguna. */
    async prepare() {
      if (this.ctx) return;
      // AudioContext dibuat & dijalankan LANGSUNG saat klik (sebelum menunggu izin mikrofon),
      // karena Safari/Chrome HP hanya mengizinkan suara di dalam aksi pengguna.
      const Ctx = window.AudioContext || window.webkitAudioContext;
      const ctx = new Ctx({ latencyHint: 'interactive' });
      this.ctx = ctx;
      ctx.resume().catch(() => {});
      try {
        const [stream, wasm] = await Promise.all([
          navigator.mediaDevices.getUserMedia({ audio: this._constraints(), video: false }),
          fetchWasm(),
        ]);
        this.stream = stream;
        const url = URL.createObjectURL(new Blob([WORKLET], { type: 'application/javascript' }));
        await ctx.audioWorklet.addModule(url);
        URL.revokeObjectURL(url);

        this.src = ctx.createMediaStreamSource(this.stream);
        this.cap = new AudioWorkletNode(ctx, 'dr-capture', {
          processorOptions: { wasm: wasm ? wasm.slice(0) : null, iso: this.isolation },
        });
      } catch (e) {
        if (this.stream) this.stream.getTracks().forEach((t) => t.stop());
        ctx.close().catch(() => {});
        this.ctx = this.stream = null;
        throw e;
      }
      this.cap.port.onmessage = (e) => {
        const d = e.data;
        if ('ready' in d) { this.isolationReady = d.ready; if (this.onIsolation) this.onIsolation(); }
        if (d.frame) this._onFrame(d.frame, d.level);
      };
      const silent = ctx.createGain();
      silent.gain.value = 0;
      this.src.connect(this.cap);
      this.cap.connect(silent);
      silent.connect(ctx.destination);

      this.play = new AudioWorkletNode(ctx, 'dr-playback', { outputChannelCount: [2] });
      this.play.connect(ctx.destination);
      this.cap.port.postMessage({ muted: this.muted });
      try { await ctx.resume(); } catch (_) {}
    }

    /** true jika browser menahan audio sampai pengguna mengklik halaman */
    get needsGesture() { return !!this.ctx && this.ctx.state !== 'running'; }
    resume() { if (this.ctx) return this.ctx.resume(); }

    /** Mulai kirim & terima suara */
    start() {
      this.active = true;
      if (this.play) this.play.port.postMessage('reset');
    }

    _onFrame(f, level) {
      const pcm = new Int16Array(f.length);
      for (let i = 0; i < f.length; i++) {
        const v = f[i] > 1 ? 1 : f[i] < -1 ? -1 : f[i];
        pcm[i] = v * 32767;
      }
      if (this.onLevel) this.onLevel(this.muted ? 0 : level);
      if (this.active) this.send(pcm.buffer);
    }

    /** Audio dari pihak lain (PCM 16-bit 16 kHz) */
    receive(buf) {
      if (!this.active || !this.play || buf.byteLength < 2) return;
      const pcm = new Int16Array(buf, 0, buf.byteLength >> 1);
      const f = new Float32Array(pcm.length);
      for (let i = 0; i < pcm.length; i++) f[i] = pcm[i] / 32768;
      this.play.port.postMessage(f, [f.buffer]);
    }

    setMuted(m) {
      this.muted = !!m;
      if (this.cap) this.cap.port.postMessage({ muted: this.muted });
    }

    /** Isolasi suara (RNNoise) seperti di Discord: hanya suara bicara yang terkirim */
    setIsolation(on) {
      this.isolation = !!on;
      try { localStorage.setItem(ISO_KEY, this.isolation ? '1' : '0'); } catch (_) {}
      if (this.cap) this.cap.port.postMessage({ iso: this.isolation });
      const track = this.stream && this.stream.getAudioTracks()[0];
      if (track && track.applyConstraints) track.applyConstraints(this._constraints()).catch(() => {});
    }

    stop() {
      this.active = false;
      if (this.stream) this.stream.getTracks().forEach((t) => t.stop());
      if (this.ctx) this.ctx.close().catch(() => {});
      this.stream = this.ctx = this.src = this.cap = this.play = null;
    }
  }

  window.DRVoice = DRVoice;
})();
