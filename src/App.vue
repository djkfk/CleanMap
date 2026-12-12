<script setup lang="ts">
import { onMounted } from "vue";
import AiSettingsModal from "./components/AiSettingsModal.vue";
import CleanupCart from "./components/CleanupCart.vue";
import CleanupModals from "./components/CleanupModals.vue";
import TopHeader from "./components/TopHeader.vue";
import TreemapView from "./components/TreemapView.vue";
import WikiCard from "./components/WikiCard.vue";
import { useScanStore } from "./stores/scanStore";

const scanStore = useScanStore();

onMounted(() => {
  void scanStore.initContext();
});
</script>

<template>
  <div class="h-screen flex flex-col overflow-hidden bg-slate-100 text-slate-900">
    <TopHeader />

    <!-- 中央主工作台：宽屏左右分栏 (68% / 32%)，窄屏上下堆叠 -->
    <main class="flex-1 min-h-0 flex flex-col lg:flex-row">
      <div class="flex-1 lg:w-[68%] min-h-64 min-w-0">
        <TreemapView />
      </div>
      <div class="h-80 lg:h-full lg:w-[32%] lg:min-w-80 shrink-0 min-h-0">
        <WikiCard />
      </div>
    </main>

    <CleanupCart />
    <CleanupModals />
    <AiSettingsModal />

    <!-- 轻量 Toast -->
    <Transition name="fade">
      <div
        v-if="scanStore.toastMessage"
        class="fixed bottom-16 right-5 z-50 rounded-lg bg-slate-900/90 text-white px-4 py-2 text-xs shadow-lg"
      >
        {{ scanStore.toastMessage }}
      </div>
    </Transition>
  </div>
</template>
