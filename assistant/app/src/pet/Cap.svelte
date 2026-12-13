<script lang="ts">
  // The built-in pet: a chibi head in a teal cap, drawn in SVG and animated with
  // CSS, so the app ships without art assets. Idle it looks smug and winks now
  // and then; each Jar-vis state gets its own face.
  let { state, level = 0 }: { state: string; level?: number } = $props();

  // Mic level (RMS, usually 0–0.3) mapped to a visible pulse.
  const pulse = $derived(state === "listening" ? 1 + Math.min(level * 2.2, 0.18) : 1);

  // Which eyes, brows and mouth each state shows.
  const eyes = $derived.by(() => {
    switch (state) {
      case "listening":
      case "permission":
        return "open";
      case "transcribing":
        return "glance";
      case "sleeping":
        return "closed";
      case "error":
        return "cross";
      case "offline":
        return "flat";
      default:
        return "smug";
    }
  });
  const mouth = $derived.by(() => {
    switch (state) {
      case "speaking":
        return "talk";
      case "error":
      case "offline":
        return "frown";
      case "sleeping":
      case "permission":
        return "o";
      default:
        return "cat";
    }
  });
</script>

<svg class="cap {state}" viewBox="0 0 128 128" aria-hidden="true">
  <defs>
    <linearGradient id="cap-dome" x1="0" y1="0" x2="0.35" y2="1">
      <stop offset="0%" stop-color="var(--cap-hi)" />
      <stop offset="100%" stop-color="var(--cap-lo)" />
    </linearGradient>
    <radialGradient id="cap-face" cx="50%" cy="38%" r="70%">
      <stop offset="0%" stop-color="#fff1df" />
      <stop offset="100%" stop-color="#f6d2ad" />
    </radialGradient>
  </defs>

  {#if state === "listening"}
    <circle class="ring" cx="64" cy="72" r="52" />
  {/if}

  <g class="bounce">
    <g class="head" style="transform: scale({pulse})">
      <!-- Hair behind the face: messy tufts on both sides. -->
      <g class="hair">
        <path d="M32 60 Q14 62 3 77 Q15 77 19 80 Q7 90 5 104 Q19 97 27 93 Q23 104 27 114 Q38 101 42 90 Z" />
        <path d="M96 60 Q114 62 125 77 Q113 77 109 80 Q121 90 123 104 Q109 97 101 93 Q105 104 101 114 Q90 101 86 90 Z" />
      </g>

      <!-- Face: a wide, soft mochi shape. -->
      <path class="face" d="M22 82 C22 60 40 52 64 52 C88 52 106 60 106 82 C106 104 88 114 64 114 C40 114 22 104 22 82 Z" />
      <ellipse class="blush" cx="37" cy="96" rx="7" ry="4.5" />
      <ellipse class="blush" cx="91" cy="96" rx="7" ry="4.5" />

      <!-- Fringe under the cap, pointing down. -->
      <path
        class="hair"
        d="M24 64 Q26 76 33 80 Q34 72 39 68 Q41 78 49 81 Q49 72 54 68 Q58 78 67 79 Q65 71 70 67 Q75 77 84 77 Q82 69 87 66 Q92 74 100 74 Q99 66 104 64 Q90 56 64 56 Q38 56 24 64 Z"
      />

      <!-- Brows. -->
      <g class="brows">
        {#if eyes === "open"}
          <path d="M39 75 Q46 71 53 74" />
          <path d="M75 74 Q82 71 89 75" />
        {:else if eyes === "cross" || eyes === "flat"}
          <path d="M39 76 L53 79" />
          <path d="M75 79 L89 76" />
        {:else if eyes === "closed"}
          <path d="M40 79 Q46 77 52 79" />
          <path d="M76 79 Q82 77 88 79" />
        {:else}
          <!-- Smug: low and straight, the outer ends a little higher. -->
          <path d="M37 76 L54 79" />
          <path d="M74 79 L91 76" />
        {/if}
      </g>

      <!-- Eyes. -->
      <g class="eyes">
        {#if eyes === "smug"}
          <!-- Half-closed: a heavy lid with the pupil peeking out under it. -->
          <g class="eye-l">
            <path class="pupil" d="M41 87 a6.5 6.5 0 0 0 13 0 Z" />
            <path class="lid" d="M37 87 L57 86" />
          </g>
          <g class="eye-r open-r">
            <path class="pupil" d="M75 87 a6.5 6.5 0 0 0 13 0 Z" />
            <path class="lid" d="M71 86 L91 87" />
          </g>
          <path class="wink" d="M72 90 Q81 80 90 90" />
        {:else if eyes === "glance"}
          <!-- Looking aside, like the tilted pose. -->
          <path class="pupil" d="M38 86 a6.5 6.5 0 0 0 13 0 Z" />
          <path class="lid" d="M37 86 L57 86" />
          <path class="pupil" d="M72 86 a6.5 6.5 0 0 0 13 0 Z" />
          <path class="lid" d="M71 86 L91 86" />
        {:else if eyes === "open"}
          <ellipse class="pupil" cx="47" cy="88" rx="6" ry="7" />
          <ellipse class="pupil" cx="81" cy="88" rx="6" ry="7" />
          <circle class="glint" cx="49.5" cy="85.5" r="2.2" />
          <circle class="glint" cx="83.5" cy="85.5" r="2.2" />
        {:else if eyes === "closed"}
          <path class="lid" d="M40 86 Q47 91 54 86" />
          <path class="lid" d="M74 86 Q81 91 88 86" />
        {:else if eyes === "cross"}
          <path class="lid" d="M42 82 l9 9 m0 -9 l-9 9" />
          <path class="lid" d="M77 82 l9 9 m0 -9 l-9 9" />
        {:else}
          <path class="lid" d="M40 87 h14" />
          <path class="lid" d="M74 87 h14" />
        {/if}
      </g>

      <!-- Mouth. -->
      {#if mouth === "cat"}
        <path class="line" d="M57 99 q3.5 4 7 0 q3.5 4 7 0" />
      {:else if mouth === "talk"}
        <g class="talk">
          <path class="inside" d="M55 96 q9 12 18 0 Z" />
          <path class="tongue" d="M59.5 101.5 q4.5 -3 9 0 q-4.5 3.5 -9 0 Z" />
        </g>
      {:else if mouth === "o"}
        <ellipse class="inside" cx="64" cy="100" rx="3" ry="3.2" />
      {:else}
        <path class="line" d="M57 102 q7 -5 14 0" />
      {/if}

      <!-- Cap: dome, shine, band and a short brim to the front left. -->
      <g class="hat">
        <path class="dome" d="M22 64 C20 34 40 16 66 16 C92 16 110 34 106 62 Q64 50 22 64 Z" />
        <path class="shine" d="M38 34 Q46 22 62 21 Q52 26 46 36 Q41 39 38 34 Z" />
        <path class="band" d="M20 62 Q64 47 108 60 Q111 68 104 68 Q64 56 24 70 Q17 69 20 62 Z" />
        <path class="brim" d="M22 64 Q8 64 6 72 Q12 79 30 72 Z" />
      </g>
    </g>
  </g>

  {#if state === "transcribing" || state === "working" || state === "sending"}
    <g class="dots">
      <circle cx="98" cy="18" r="4" />
      <circle cx="110" cy="12" r="4" />
      <circle cx="122" cy="18" r="4" />
    </g>
  {/if}
  {#if state === "permission"}
    <g class="alert">
      <circle cx="108" cy="26" r="14" />
      <path d="M108 17 v11 M108 33 v1" />
    </g>
  {/if}
  {#if state === "sleeping"}
    <text class="zzz" x="100" y="36">z</text>
    <text class="zzz late" x="112" y="22">z</text>
  {/if}
</svg>

<style>
  .cap {
    --cap-hi: #49c2ad;
    --cap-lo: #23806f;
    --cap-band: #1d6b5e;
    --hair: #3a2a2a;
    --ink: #2a1d1d;
    width: 100%;
    height: 100%;
    overflow: visible;
    filter: drop-shadow(0 4px 6px rgba(0, 0, 0, 0.45));
  }
  .cap.error {
    --cap-hi: #f08a8a;
    --cap-lo: #b03a3a;
    --cap-band: #8e2c2c;
  }
  .cap.permission {
    --cap-hi: #fcd36b;
    --cap-lo: #c98a16;
    --cap-band: #a06c0e;
  }
  .cap.offline {
    filter: drop-shadow(0 4px 6px rgba(0, 0, 0, 0.45)) grayscale(0.85) brightness(0.8);
  }

  .hair path,
  path.hair {
    fill: var(--hair);
  }
  .face {
    fill: url(#cap-face);
  }
  .blush {
    fill: #f39a8c;
    opacity: 0.65;
  }
  .dome {
    fill: url(#cap-dome);
  }
  .shine {
    fill: rgba(255, 255, 255, 0.5);
  }
  .band,
  .brim {
    fill: var(--cap-band);
  }

  .brows path,
  .lid,
  .line {
    fill: none;
    stroke: var(--ink);
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  .brows path {
    stroke-width: 4;
  }
  .lid {
    stroke-width: 4.5;
  }
  .line {
    stroke-width: 2.6;
  }
  .pupil,
  .inside {
    fill: var(--ink);
  }
  .tongue {
    fill: #e9736b;
  }
  .glint {
    fill: #fff;
  }
  .wink {
    fill: none;
    stroke: var(--cap-lo);
    stroke-width: 3.5;
    stroke-linecap: round;
    opacity: 0;
  }

  .head {
    transform-origin: 64px 84px;
    transition: transform 70ms linear;
  }
  .bounce {
    transform-origin: 64px 114px;
    animation: breathe 4s ease-in-out infinite;
  }
  .working .bounce,
  .sending .bounce {
    animation: bounce 0.7s ease-in-out infinite;
  }
  .transcribing .bounce {
    animation: tilt 2.4s ease-in-out infinite;
  }
  .permission .bounce {
    animation: wiggle 0.5s ease-in-out infinite;
  }
  .sleeping .bounce {
    animation: doze 6s ease-in-out infinite;
  }
  .offline .bounce,
  .error .bounce {
    animation: none;
  }

  /* Idle: a slow blink, and a wink about every nine seconds. */
  .eyes {
    transform-origin: 64px 86px;
  }
  .idle .eyes,
  .speaking .eyes,
  .listening .eyes {
    animation: blink 5s infinite;
  }
  .idle .open-r {
    animation: hide-for-wink 9s infinite;
  }
  .idle .wink {
    animation: show-wink 9s infinite;
  }

  .talk {
    transform-origin: 64px 96px;
    animation: talk 0.28s ease-in-out infinite alternate;
  }

  .ring {
    fill: none;
    stroke: var(--accent);
    stroke-width: 3;
    opacity: 0.7;
    transform-origin: 64px 72px;
    animation: ring 1.1s ease-out infinite;
  }
  .dots circle {
    fill: var(--accent);
    animation: dot 1s ease-in-out infinite;
  }
  .dots circle:nth-child(2) {
    animation-delay: 0.15s;
  }
  .dots circle:nth-child(3) {
    animation-delay: 0.3s;
  }
  .alert circle {
    fill: #dc2626;
  }
  .alert path {
    stroke: #fff;
    stroke-width: 4;
    stroke-linecap: round;
  }
  .alert {
    transform-origin: 108px 26px;
    animation: pop 0.8s ease-in-out infinite;
  }
  .zzz {
    fill: #cfe9e4;
    font: 700 16px sans-serif;
    animation: float 2.4s ease-in-out infinite;
  }
  .zzz.late {
    font-size: 12px;
    animation-delay: 1.2s;
  }

  @keyframes breathe {
    50% {
      transform: scale(1.025, 0.975);
    }
  }
  @keyframes bounce {
    50% {
      transform: translateY(-7px) scale(0.97, 1.04);
    }
  }
  @keyframes tilt {
    0%,
    100% {
      transform: rotate(0deg);
    }
    50% {
      transform: rotate(-7deg);
    }
  }
  @keyframes doze {
    0%,
    100% {
      transform: rotate(4deg) scale(1, 1);
    }
    50% {
      transform: rotate(4deg) scale(1.02, 0.97);
    }
  }
  @keyframes wiggle {
    25% {
      transform: rotate(-4deg);
    }
    75% {
      transform: rotate(4deg);
    }
  }
  @keyframes blink {
    0%,
    94%,
    100% {
      transform: scaleY(1);
    }
    97% {
      transform: scaleY(0.15);
    }
  }
  @keyframes hide-for-wink {
    0%,
    60%,
    72%,
    100% {
      opacity: 1;
    }
    62%,
    70% {
      opacity: 0;
    }
  }
  @keyframes show-wink {
    0%,
    60%,
    72%,
    100% {
      opacity: 0;
    }
    62%,
    70% {
      opacity: 1;
    }
  }
  @keyframes talk {
    from {
      transform: scaleY(0.4);
    }
    to {
      transform: scaleY(1.2);
    }
  }
  @keyframes ring {
    from {
      transform: scale(0.9);
      opacity: 0.8;
    }
    to {
      transform: scale(1.2);
      opacity: 0;
    }
  }
  @keyframes dot {
    0%,
    100% {
      transform: translateY(0);
      opacity: 0.4;
    }
    50% {
      transform: translateY(-5px);
      opacity: 1;
    }
  }
  @keyframes pop {
    50% {
      transform: scale(1.15);
    }
  }
  @keyframes float {
    0% {
      transform: translateY(4px);
      opacity: 0;
    }
    50% {
      opacity: 1;
    }
    100% {
      transform: translateY(-8px);
      opacity: 0;
    }
  }
</style>
