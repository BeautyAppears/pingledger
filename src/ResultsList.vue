<script setup lang="ts">
import { ref } from 'vue';
import { NPopconfirm, NTooltip } from 'naive-ui';
import AppIcon from './AppIcon.vue';
import { formatStamp, type RunInfo } from './records';

const props = defineProps<{
  runs: RunInfo[];
  currentId: number | null;
  viewingId: number | null;
  sessionActive: boolean;
  loading: boolean;
  error: string;
}>();

const emit = defineEmits<{
  open: [run: RunInfo];
  rename: [run: RunInfo];
  remove: [run: RunInfo];
  showAll: [];
}>();

const confirmId = ref<number | null>(null);

/** 侧栏尽量短：未命名（还没结束）的组只显示占位文字，完整时间放到提示里。 */
function shortName(run: RunInfo): string {
  return run.name || '未命名结果';
}

function onConfirmShow(runId: number, visible: boolean): void {
  confirmId.value = visible ? runId : (confirmId.value === runId ? null : confirmId.value);
}
</script>

<template>
  <div class="side-runs">
    <div class="side-heading">
      <span>保存结果列表</span>
      <span class="group-count">{{ props.runs.length }}</span>
    </div>

    <p v-if="props.error" class="side-error" role="alert" :title="props.error">{{ props.error }}</p>

    <ul v-if="props.runs.length" class="run-list">
      <li
        v-for="run in props.runs"
        :key="run.id"
        class="run-item"
        :class="{
          current: run.id === props.currentId,
          viewing: run.id === props.viewingId,
          confirming: confirmId === run.id,
        }"
      >
        <button
          type="button"
          class="run-open"
          :title="formatStamp(run.startedAt) + ' · ' + run.sampleCount + ' 条样本'"
          @click="emit('open', run)"
        >
          <span class="run-name">{{ shortName(run) }}</span>
          <small>{{ run.sampleCount }} 条<template v-if="run.endedAt === null"> · 进行中</template></small>
        </button>
        <span class="run-actions">
          <NTooltip :delay="250">
            <template #trigger>
              <button
                type="button"
                class="row-action"
                :aria-label="'重命名 ' + shortName(run)"
                @click="emit('rename', run)"
              >
                <AppIcon name="pencil" :size="13" />
              </button>
            </template>
            重命名
          </NTooltip>
          <NPopconfirm
            :disabled="props.sessionActive"
            placement="right"
            :positive-button-props="{ type: 'error', size: 'tiny' }"
            :negative-button-props="{ size: 'tiny' }"
            positive-text="删除"
            negative-text="取消"
            @positive-click="emit('remove', run)"
            @update:show="(v) => onConfirmShow(run.id, v)"
          >
            <template #trigger>
              <button
                type="button"
                class="row-action danger-hover"
                :title="props.sessionActive ? '请先结束当前监测' : '删除结果'"
                :aria-label="'删除 ' + shortName(run)"
                :disabled="props.sessionActive"
              >
                <AppIcon name="trash" :size="13" />
              </button>
            </template>
            删除「{{ shortName(run) }}」及其 {{ run.sampleCount }} 条样本？
          </NPopconfirm>
        </span>
      </li>
    </ul>
    <p v-else-if="props.loading" class="side-empty">正在读取…</p>
    <p v-else class="side-empty">还没有保存的结果。结束监测后会出现在这里。</p>

    <button type="button" class="side-all" @click="emit('showAll')">查看全部结果</button>
  </div>
</template>
