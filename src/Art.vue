<template>
<svg viewBox="0 0 246 135" class="art" aria-hidden="true">
  <defs>
    <linearGradient id="disk" x1="0" x2="1" y1="0" y2="1"><stop stop-color="#675c56"/><stop offset=".47" stop-color="#221f20"/><stop offset="1" stop-color="#473935"/></linearGradient>
    <linearGradient id="jacket" x1="0" x2=".8" y1="0" y2="1"><stop stop-color="#ff916e"/><stop offset="1" stop-color="#e94727"/></linearGradient>
    <clipPath id="cut"><rect x="28" y="21" rx="5" width="111" height="111"/></clipPath>
  </defs>
  <g transform="rotate(10 146 79)">
    <circle cx="148" cy="79" r="63" fill="url(#disk)"/>
    <circle v-for="i in 13" :key="i" cx="148" cy="79" :r="26+i*2.6" fill="none" stroke="#fbe3c5" opacity=".16" stroke-width=".65"/>
    <path d="M148 79L192 34A63 63 0 0 1 210 69Z" fill="#fff" opacity=".09"/>
    <circle cx="148" cy="79" r="23" fill="#ffb98d"/><circle cx="148" cy="79" r="17" stroke="#cf5028" fill="none"/><circle cx="148" cy="79" r="4" fill="#fff4eb"/>
  </g>
  <g transform="rotate(-12 75 85)" clip-path="url(#cut)">
    <rect x="28" y="21" width="111" height="111" fill="url(#jacket)"/>
    <circle cx="88" cy="92" r="41" fill="#ffce8f"/>
    <path d="M22 84Q60 68 89 103T146 83V145H22" fill="#fe7546"/>
    <path d="M24 82Q54 126 95 98T145 86V140H16" fill="#a83221"/>
    <path d="M22 101Q50 80 88 112T150 97V139H18" fill="#492e2b"/>
    <path d="M40 33h21M40 37h13M40 41h24" stroke="#ffdbc3" stroke-width="1.6"/>
  </g>
  <path d="M208 3q1 14 13 14q-12 1-13 14q-1-13-13-14q12 0 13-14M226 30q0 7 7 7q-7 0-7 7q0-7-7-7q7 0 7-7" fill="#f15938"/>
</svg>
</template>
