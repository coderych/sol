begin;
create extension if not exists pgtap with schema extensions;
set local search_path = public, extensions;
select plan(44);

insert into auth.users(id, email) values
  ('11111111-1111-4111-8111-111111111111', 'workspace-one@example.test'),
  ('22222222-2222-4222-8222-222222222222', 'workspace-two@example.test');

select is((select count(*) from information_schema.tables where table_schema = 'sync' and table_type = 'BASE TABLE'), 10::bigint, 'six sync tables, packages, revisions, devices and upload manifests');
select ok(not has_table_privilege('authenticated', 'sync.user_plugin_data', 'select'), 'no direct client reads');
select ok(not has_table_privilege('authenticated', 'sync.user_settings', 'update'), 'no writes around version checks');
select is((select public from storage.buckets where id='workspace-clipboard'), false, 'clipboard bucket is private');

set local role anon;
select throws_ok($$select workspace_page('profile',0)$$, '42501', null, 'signed out cannot read');
select throws_ok($$select workspace_commit('profile','[]')$$, '42501', null, 'signed out cannot write');
reset role;

set local role authenticated;
select throws_ok($$select workspace_page('profile',0)$$, '42501', 'Sign in required', 'authenticated role still requires a user subject');
set local request.jwt.claim.sub = '11111111-1111-4111-8111-111111111111';
-- Simulate the Storage API's metadata operation inside this rollback-only test.
set local storage.allow_delete_query = 'true';
select is(workspace_commit('profile','[{"key":["name"],"expected":0,"body":"First Member"}]'), '[1]'::jsonb, 'write account profile');
select is(workspace_commit('preferences','[{"key":["theme"],"expected":0,"body":"dark"},{"key":["show_recent"],"expected":0,"body":false},{"key":["max_results"],"expected":0,"body":30}]'), '[2,3,4]'::jsonb, 'independent, typed preference revisions');
select is(workspace_commit('preferences','[{"key":["theme"],"expected":0,"body":"light"},{"key":["language"],"expected":0,"body":"en-US"}]'), '[null,5]'::jsonb, 'stale device cannot overwrite and unrelated edits still commit');
select is(workspace_commit('preferences','[{"key":["theme"],"expected":0,"body":"dark"}]'), '[2]'::jsonb, 'replay of an acknowledged or lost response does not create a revision');
select is(workspace_page('preferences',2), '[{"key":["show_recent"],"revision":3,"body":false},{"key":["max_results"],"revision":4,"body":30},{"key":["language"],"revision":5,"body":"en-US"}]'::jsonb, 'cursor returns only newer rows in commit order');
select throws_ok($$select workspace_commit('preferences','[{"key":["max_results"],"expected":4,"body":"wrong type"}]')$$,'23514',null,'wrong preference type cannot be stored');
select throws_ok($$select workspace_page('unknown',0)$$,'22023',null,'reject unknown domain');

reset role;
insert into storage.objects(bucket_id,name,metadata) values ('plugin-packages',repeat('a',64)||'.zip','{"size":12,"mimetype":"application/zip"}');
select is(workspace_publish_package('11111111-1111-4111-8111-111111111111','org.sol.example','1.2.0',repeat('a',64),12,true,0), '{"revision":6}'::jsonb, 'verified installation shares the account revision sequence');
set local role authenticated;
select is(workspace_commit('options', jsonb_build_array(jsonb_build_object('key',array['org.sol.example'],'expected',0,'body',jsonb_build_object('schema',repeat('f',64),'values','{"layout":"compact"}'::jsonb)))), '[7]'::jsonb, 'write plugin options');
select throws_ok($$select workspace_commit('options',jsonb_build_array(jsonb_build_object('key',array['other'],'expected',0,'body',jsonb_build_object('schema',repeat('1',64)::numeric,'values','{}'::jsonb))))$$,'22023','Invalid plugin settings','schema digest must be a string');
select is(workspace_commit('entries','[{"key":["org.sol.example","nullable"],"expected":0,"body":{"value":null}}]'), '[8]'::jsonb, 'JSON null is plugin data, not a deletion');
select is(workspace_page('entries',0)->0->'body', '{"value":null}'::jsonb, 'stored JSON null round trips');
select is(workspace_commit('entries','[{"key":["org.sol.example","nullable"],"expected":8,"body":null}]'), '[9]'::jsonb, 'remove plugin key');
select is(workspace_page('entries',8)->0->'body', 'null'::jsonb, 'warn devices of key deletion');
select is(workspace_commit('entries','[{"key":["org.sol.example","nullable"],"expected":8,"body":null}]'), '[9]'::jsonb, 'replaying deletion preserves its revision');

select is(workspace_commit('clipboard','[{"key":["clipboard-e0000000-0000-4000-8000-000000000001"],"expected":0,"body":{"copiedAt":123,"pinned":false,"text":"private","image":null}}]'), '[10]'::jsonb, 'store portable clipboard text');
do $$begin
  perform set_config('workspace.test_path','11111111-1111-4111-8111-111111111111/clipboard-e0000000-0000-4000-8000-000000000002/' || repeat('a',64),true);
  perform set_config('workspace.test_picture',jsonb_build_array(jsonb_build_object('key',array['clipboard-e0000000-0000-4000-8000-000000000002'],'expected',0,'body',
    jsonb_build_object('copiedAt',124,'pinned',false,'text',null,'image',jsonb_build_object('digest',repeat('a',64),'mime','image/png','bytes',7,'width',1,'height',2))))::text,true);
end$$;
select throws_ok($$select workspace_commit('clipboard',current_setting('workspace.test_picture')::jsonb)$$,'22023','Clipboard attachment has not been uploaded','cannot reference a missing image');
select is(workspace_prepare_clip(current_setting('workspace.test_picture')::jsonb#>>'{0,key,0}',current_setting('workspace.test_picture')::jsonb#>'{0,body}'),'ready','reserve the image upload');
select lives_ok($$insert into storage.objects(bucket_id,name,metadata) values ('workspace-clipboard',current_setting('workspace.test_path'),' {"size":7,"mimetype":"image/png"}')$$,'owner can upload to its own namespace');
select throws_ok($$select workspace_commit('clipboard',jsonb_set(current_setting('workspace.test_picture')::jsonb,'{0,body,image,width}','"1"'))$$,'22023','Invalid clipboard image','image dimensions must be numbers for an exact round trip');
select is(workspace_commit('clipboard',current_setting('workspace.test_picture')::jsonb), '[11]'::jsonb, 'uploaded image metadata can be attached');
select is((select count(*) from storage.objects where bucket_id='workspace-clipboard'),1::bigint,'owner can read image');
with removed as (delete from storage.objects where bucket_id='workspace-clipboard' returning name)
select is((select count(*) from removed),0::bigint,'live image cannot be deleted');

set local request.jwt.claim.sub = '22222222-2222-4222-8222-222222222222';
select is(workspace_page('profile',0), '[]'::jsonb, 'another member cannot read profile');
select is(workspace_page('clipboard',0), '[]'::jsonb, 'another member cannot read clipboard');
select is(workspace_commit('profile','[{"key":["name"],"expected":0,"body":"Second Member"}]'), '[1]'::jsonb, 'another member writes to an independent namespace');
select is((select count(*) from storage.objects where bucket_id='workspace-clipboard'),0::bigint,'another member cannot see image');
select throws_ok($$insert into storage.objects(bucket_id,name) values ('workspace-clipboard',replace(current_setting('workspace.test_path'),repeat('a',64),repeat('b',64)))$$,'42501',null,'cannot upload to another member namespace');

set local request.jwt.claim.sub = '11111111-1111-4111-8111-111111111111';
select is(workspace_page('profile',0)->0->>'body', 'First Member', 'another member cannot overwrite profile');
select is(workspace_commit('clipboard','[{"key":["clipboard-e0000000-0000-4000-8000-000000000002"],"expected":11,"body":null}]'), '[12]'::jsonb, 'deletion retires clipboard identity');
select is(workspace_retired_images(), jsonb_build_array(current_setting('workspace.test_path')), 'retired image is discoverable for cleanup');
with removed as (delete from storage.objects where bucket_id='workspace-clipboard' returning name)
select is((select count(*) from removed),1::bigint,'retired image is removable');
select is(workspace_retired_images(), '[]'::jsonb, 'deleted Storage objects no longer need cleanup');
select throws_ok($$insert into storage.objects(bucket_id,name) values ('workspace-clipboard',current_setting('workspace.test_path'))$$,'42501',null,'cannot re-upload a retired image');
select throws_ok($$select workspace_commit('clipboard',jsonb_set(current_setting('workspace.test_picture')::jsonb,'{0,expected}','12'))$$,'22023','Clipboard content is immutable','a retired clip cannot be resurrected');

select is(workspace_commit('clipboard','[{"key":["clipboard-e0000000-0000-4000-8000-000000000003"],"expected":0,"body":{"copiedAt":253402300799999,"pinned":false,"text":"latest timestamp","image":null}}]'), '[13]'::jsonb, 'the largest supported timestamp is accepted');
select is(workspace_page('clipboard',12)->0->'body'->'copiedAt','253402300799999'::jsonb,'the millisecond timestamp round trips exactly');

select * from finish();
rollback;
