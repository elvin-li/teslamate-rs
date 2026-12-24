import { defineConfig } from 'vite';
import preact from '@preact/preset-vite';
import purgecss from '@fullhuman/postcss-purgecss';

export default defineConfig(({ command }) => ({
  base: './',
  plugins: [preact()],
  css: {
    preprocessorOptions: {
      scss: {
        silenceDeprecations: ['import', 'legacy-js-api', 'global-builtin'],
      },
    },
    ...(command === 'build'
      ? {
          postcss: {
            plugins: [
              purgecss({
                content: ['./index.html', './src/**/*.{ts,tsx}'],
                defaultExtractor: (content: string) =>
                  content.match(/[\w-/:]+(?<!:)/g) || [],
                safelist: {
                  standard: [
                    'html',
                    'body',
                    'is-active',
                    'is-loading',
                    'is-disabled',
                    'is-open',
                    'is-hidden',
                    'is-clipped',
                    'is-selected',
                    'is-focused',
                    'is-hovered',
                    'is-dark',
                    'is-light',
                    'is-primary',
                    'is-link',
                    'is-info',
                    'is-success',
                    'is-warning',
                    'is-danger',
                    'is-small',
                    'is-normal',
                    'is-medium',
                    'is-large',
                    'is-fullwidth',
                    'is-rounded',
                    'is-outlined',
                    'is-inverted',
                    'is-static',
                    'has-text-success',
                    'has-text-danger',
                    'has-text-warning',
                    'has-text-info',
                    'has-text-grey',
                    'has-text-grey-light',
                    'has-text-weight-semibold',
                    'has-text-weight-bold',
                    'has-background-light',
                    'has-background-dark',
                  ],
                  greedy: [/^leaflet-/, /^tm-/, /^gf-/, /^theme-/, /^switch/, /^modal/],
                  variables: [/^--tm-/, /^--gf-/],
                },
                variables: true,
              }),
            ],
          },
        }
      : {}),
  },
  build: {
    target: 'es2022',
    cssCodeSplit: false,
    sourcemap: false,
    chunkSizeWarningLimit: 700,
    rollupOptions: {
      output: {
        manualChunks(id) {
          if (id.includes('node_modules/echarts') || id.includes('node_modules/zrender')) {
            return 'echarts';
          }
          if (!id.endsWith('.css') && id.includes('node_modules/leaflet')) {
            return 'leaflet';
          }
        },
      },
    },
  },
  server: {
    proxy: {
      '/api': 'http://127.0.0.1:4000',
      '/ws': { target: 'ws://127.0.0.1:4000', ws: true },
    },
  },
}));
