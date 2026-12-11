const fs = require('node:fs');
const path = require('node:path');

const esbuild = require('esbuild');
const lucide = path.resolve(path.dirname(require.resolve('@lucide/vue')), '../..');
const desktop = process.argv.includes('--desktop');
const desktopOutput = desktop && process.argv[process.argv.indexOf('--desktop') + 1];
const reading = desktop || process.argv.includes('--reading');
const variant = reading ? path.resolve(__dirname, '../reading-preview') : __dirname;
const output = path.resolve(__dirname, desktop ? (desktopOutput || '../../target/desktop/release/studio-ui/index.html')
  : reading ? '../studio-reading-review.html' : '../studio-focus-review.html');

esbuild.build({
  entryPoints: [path.join(__dirname, 'entry.js')],
  bundle: true, write: false, minify: true, format: 'iife',
  target: 'chrome110',
  alias: {
    vue: require.resolve('vue/dist/vue.esm-bundler.js'),
  },
  define: {
    'process.env.NODE_ENV': '"production"',
    __VUE_OPTIONS_API__: 'true',
    __VUE_PROD_DEVTOOLS__: 'false',
    __VUE_PROD_HYDRATION_MISMATCH_DETAILS__: 'false',
  },
  legalComments: 'inline',
}).then(({ outputFiles }) => {
  const template = fs.readFileSync(path.join(variant, 'preview.html'), 'utf8');
  const css = fs.readFileSync(path.join(variant, 'preview.css'), 'utf8');
  const lucideLicense = fs.readFileSync(path.join(lucide, 'LICENSE'), 'utf8').trim();
  const javascript = ('/* @license @lucide/vue\n' + lucideLicense + '\n*/\n' + outputFiles[0].text)
    .replace(/<\/script/gi, '<\\/script');
  fs.mkdirSync(path.dirname(output), { recursive: true });
  fs.writeFileSync(output, template.replace('<!-- PREVIEW_CSS -->', () => css)
    .replace('<!-- PREVIEW_JS -->', () => javascript));
  console.log(output);
}).catch((error) => {
  console.error(error);
  process.exitCode = 1;
});
