// v1 releases only patches of Medius and gameplay; see CONTRIBUTING.md.
// Offline fixtures use the same release-please version bundled by the pinned action.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const {Manifest} = require('release-please/build/src/manifest');
const YAML = require('yaml');
const {validateTitle} = require('../tools/check-pr-title.cjs');
assert.equal(require('release-please/package.json').version, '17.6.0');
const root = path.resolve(__dirname, '..');
const config = JSON.parse(fs.readFileSync(path.join(root, 'release-please-config.json')));
const current = JSON.parse(fs.readFileSync(path.join(root, '.release-please-manifest.json')));
const chartPath = 'charts/mag-recomp-server';
const paths = ['horizon', 'gameplay'];
// The manifest still names the portal and the chart; without a package they are never released.
const seed = {horizon:'0.16.1',gameplay:'0.21.0',portal:'0.13.0',[chartPath]:'0.14.0'};
const quiet = {info(){}, warn(){}, debug(){}, error(){}};
require('release-please/build/src/util/logger').setLogger(quiet);
const cargo = '[package]\nname = "mag-gameplay"\nversion = "0.21.0"\nedition = "2024"\n';
const lock = 'version = 4\n\n[[package]]\nname = "mag-gameplay"\nversion = "0.21.0"\n\n[[package]]\nname = "example-dependency"\nversion = "1.2.3"\n';

async function candidates(changes, versions=seed) {
  const boundaries = {horizon:'b'.repeat(40), gameplay:'c'.repeat(40)};
  const files = {'horizon/version.txt':'0.16.1\n', 'gameplay/Cargo.toml':cargo, 'gameplay/Cargo.lock':lock};
  const source = {
    repository:{owner:'example', repo:'synthetic'},
    async getFileJson(name) {
      if (name === 'release-please-config.json') return config;
      if (name === '.release-please-manifest.json') return versions;
      throw Error(`Unexpected JSON request: ${name}`);
    },
    async getFileContents(name) {
      assert.ok(name in files, `Unexpected file request: ${name}`);
      return {parsedContent:files[name], content:Buffer.from(files[name]).toString('base64'), sha:'synthetic'};
    },
    async getFileContentsOnBranch(name) { return this.getFileContents(name); },
    async *releaseIterator() {
      // Newer releases from main come first; none of them is v1's previous release.
      for (const tag of ['gameplay-v1.0.1','medius-v1.0.0','portal-v0.14.0','chart-v0.15.0','gameplay-v1.0.0']) {
        yield {tagName:tag, sha:'a'.repeat(40), notes:''};
      }
      yield {tagName:`gameplay-v${versions.gameplay}`, sha:boundaries.gameplay, notes:''};
      yield {tagName:`medius-v${versions.horizon}`, sha:boundaries.horizon, notes:''};
    },
    async *tagIterator(){},
    async *mergeCommitIterator(branch) {
      assert.equal(branch,'v1');
      for (const [index, change] of changes.entries()) {
        yield {sha:String(index + 1).repeat(40).slice(0,40), ...change};
      }
      // v1 grew out of main: its previous releases are main's release commits.
      yield {sha:boundaries.gameplay, message:'chore: release main', files:['gameplay/CHANGELOG.md']};
      yield {sha:'e'.repeat(40), message:'feat: published in gameplay 0.21.0', files:['gameplay/src/main.rs']};
      yield {sha:boundaries.horizon, message:'chore: release main', files:['horizon/CHANGELOG.md']};
      yield {sha:'d'.repeat(40), message:'feat: published in Medius 0.16.1', files:['horizon/Server.Medius/Program.cs']};
    }
  };
  const manifest = await Manifest.fromManifest(source, 'v1', undefined, undefined, {logger:quiet});
  const prs = await manifest.buildPullRequests();
  source.pullRequestIterator = async function*(branch) {
    assert.equal(branch,'v1');
    for (const pr of prs) yield {number:1, title:pr.title.toString(), body:pr.body.toString(),
      headBranchName:pr.headRefName, baseBranchName:'v1', labels:['autorelease: pending'],
      sha:'f'.repeat(40), files:pr.updates.map(u=>u.path)};
  };
  return {prs, releases:await manifest.buildReleases()};
}

async function check(name, changes, bumps, versions=seed) {
  const {prs,releases} = await candidates(changes, versions);
  assert.equal(prs.length, Object.keys(bumps).length ? 1 : 0, `${name}: one combined PR`);
  for (const pr of prs) {
    assert.equal(pr.headRefName,'release-please--branches--v1');
    // Release Please's default title, 'chore: release v1', reads back as version 1 and stops every release.
    assert.equal(pr.title.toString(),'chore(v1): release patches');
    assert.equal(validateTitle(pr.title.toString()).valid,true,`${name}: generated release title accepted`);
  }
  const components = {horizon:'medius',gameplay:'gameplay'};
  assert.deepEqual(releases.map(r=>r.tag.toString()).sort(),Object.entries(bumps).map(([p,v])=>`${components[p]}-v${v}`).sort(),`${name}: component release tags`);
  assert.deepEqual(releases.map(r=>r.path).sort(),Object.keys(bumps).sort(),`${name}: component output paths`);
  assert.ok(releases.every(r=>r.sha === 'f'.repeat(40)),`${name}: common release commit`);
  // GitHub never marks a prerelease as the repository's latest release: that is main's.
  assert.ok(releases.every(r=>r.tag.version.major !== 0 || r.prerelease === true),`${name}: never the latest release`);
  if (!prs.length) { console.log(`PASS ${name}`); return; }
  const updates = prs[0].updates;
  const versionPaths = ['horizon/version.txt','gameplay/Cargo.toml'];
  const expectedPaths = Object.keys(bumps).map(p => versionPaths[paths.indexOf(p)]).sort();
  assert.deepEqual(updates.map(u=>u.path).filter(p=>versionPaths.includes(p)).sort(), expectedPaths, `${name}: affected packages`);
  let manifestText = JSON.stringify(versions);
  for (const update of updates.filter(u=>u.path === '.release-please-manifest.json')) {
    manifestText = update.updater.updateContent(manifestText, quiet);
  }
  assert.deepEqual(JSON.parse(manifestText), {...versions,...bumps}, `${name}: complete shared manifest`);
  assert.ok(!updates.some(u=>u.path === 'version.txt' || u.path.startsWith('portal/') || u.path.startsWith('charts/')));
  if (bumps.horizon) {
    const text = updates.find(u=>u.path==='horizon/version.txt').updater.updateContent('0.16.1\n',quiet);
    assert.equal(text.trim(),bumps.horizon);
  }
  if (bumps.gameplay) {
    const text = updates.find(u=>u.path==='gameplay/Cargo.toml').updater.updateContent(cargo,quiet);
    assert.match(text,new RegExp(`version = "${bumps.gameplay.replaceAll('.','\\.')}"`));
    const updatedLock = updates.find(u=>u.path==='gameplay/Cargo.lock').updater.updateContent(lock,quiet);
    assert.match(updatedLock,new RegExp(`name = "mag-gameplay"\\nversion = "${bumps.gameplay.replaceAll('.','\\.')}"`));
    assert.match(updatedLock,/name = "example-dependency"\nversion = "1\.2\.3"/);
  }
  console.log(`PASS ${name}`);
}

function publicationContract() {
  const workflow = YAML.parse(fs.readFileSync(path.join(root,'.github/workflows/release-please.yml'),'utf8'));
  const jobs = workflow.jobs;
  for (const [component,directory,suffix] of [['medius','horizon','medius'],['gameplay','gameplay','game']]) {
    for (const [output,source] of [['release_created','release_created'],['tag_name','tag_name'],['version','version']]) {
      assert.equal(jobs['release-please'].outputs[`${component}_${output}`], `\${{ steps.release.outputs['${directory}--${source}'] }}`);
    }
    const publisher = jobs[`publish-${component}`];
    assert.equal(publisher.if, `needs.release-please.outputs.${component}_release_created == 'true'`);
    assert.ok(publisher.needs.includes('application-release-checks'));
    assert.equal(publisher.uses,'./.github/workflows/publish-image.yml');
    assert.equal(publisher.with.context,directory);
    assert.equal(publisher.with.image_suffix,suffix);
    assert.equal(publisher.with.ref,`\${{ needs.release-please.outputs.${component}_tag_name }}`);
    assert.equal(publisher.with.version,`\${{ needs.release-please.outputs.${component}_version }}`);
  }
  const appChecks = jobs['application-release-checks'];
  assert.equal(appChecks.if,"needs.release-please.outputs.medius_release_created == 'true' || needs.release-please.outputs.gameplay_release_created == 'true'");
  assert.deepEqual(Object.keys(jobs).sort(),['application-release-checks','publish-gameplay','publish-medius','release-please']);
  assert.equal(jobs['release-please'].steps.find(s=>s.id==='release').with['target-branch'],'v1');
  const publisher = YAML.parse(fs.readFileSync(path.join(root,'.github/workflows/publish-image.yml'),'utf8'));
  const metadata = publisher.jobs.publish.steps.find(s=>s.id==='meta');
  assert.ok(metadata.with.tags.includes('value=${{ inputs.version }}'));
  assert.ok(!metadata.with.tags.includes('inputs.ref'));
  assert.equal(publisher.jobs.publish.steps.find(s=>s.name==='Check out the release tag').with.ref,'${{ inputs.ref }}');
  console.log('PASS independent publication gates and plain SemVer image tags');
}

(async()=>{
  assert.deepEqual(Object.keys(config.packages).sort(), [...paths].sort());
  assert.equal(config['separate-pull-requests'],false);
  assert.match(config['bootstrap-sha'],/^[0-9a-f]{40}$/);
  assert.equal(config.versioning,'always-bump-patch');
  assert.deepEqual(Object.keys(current).sort(),Object.keys(seed).sort());
  assert.equal(fs.readFileSync(path.join(root,'horizon/version.txt'),'utf8').trim(),current.horizon);
  assert.match(fs.readFileSync(path.join(root,'gameplay/Cargo.toml'),'utf8'),new RegExp(`^version = "${current.gameplay.replaceAll('.','\\.')}"$`,'m'));
  await check('published history is not replayed',[],{});
  await check('v1 automation and documentation release nothing',[
    {message:'ci: release retail v1.0 patches from v1',files:['.github/workflows/release-please.yml','release-please-config.json']},
    {message:'fix: clarify deployment',files:['README.md']}
  ],{});
  await check('sibling directories do not release packages',[{message:'fix: synthetic sibling',files:['horizon-other/example.cs','gameplay-other/example.rs']}],{});
  await check('portal and chart changes release nothing',[
    {message:'fix: synthetic portal fix',files:['portal/src/web.rs']},
    {message:'fix: synthetic chart fix',files:[`${chartPath}/values.yaml`]}
  ],{});
  await check('Medius-only patch',[{message:'fix: synthetic Medius fix',files:['horizon/Server.Medius/Program.cs']}],{horizon:'0.16.2'});
  await check('gameplay-only patch',[{message:'fix: synthetic gameplay fix',files:['gameplay/src/main.rs']}],{gameplay:'0.21.1'});
  await check('a feature is still a patch',[{message:'feat: synthetic gameplay feature',files:['gameplay/src/main.rs']}],{gameplay:'0.21.1'});
  await check('a breaking change is still a patch',[
    {message:'feat!: synthetic breaking change\n\nBREAKING CHANGE: synthetic',files:['horizon/Server.Medius/Program.cs','gameplay/src/main.rs']}
  ],{horizon:'0.16.2',gameplay:'0.21.1'});
  await check('independent bumps in one PR',[
    {message:'fix: synthetic Medius fix',files:['horizon/Server.Medius/Program.cs']},
    {message:'perf: synthetic gameplay change',files:['gameplay/src/main.rs']}
  ],{horizon:'0.16.2',gameplay:'0.21.1'});
  await check('later patches follow v1\'s own releases',[
    {message:'fix: synthetic pair fix',files:['horizon/Server.Medius/Program.cs','gameplay/src/main.rs']}
  ],{horizon:'0.16.4',gameplay:'0.21.10'},{...seed,horizon:'0.16.3',gameplay:'0.21.9'});
  // The one way past always-bump-patch; .github/scripts/check-v1-versions.sh stops it before a tag exists.
  await check('Release-As still overrides the patch bump',[
    {message:'fix: synthetic gameplay fix\n\nRelease-As: 1.0.0',files:['gameplay/src/main.rs']}
  ],{gameplay:'1.0.0'});
  publicationContract();
})().catch(error=>{console.error(error);process.exitCode=1;});
