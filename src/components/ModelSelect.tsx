import React from "react";
import { ModelPicker } from "./ModelPicker";

interface ModelSelectProps {
  selectedModel: string;
  imageModels: string[];
  allModels: string[];
  loading: boolean;
  onSelect: (model: string) => void;
  onRefresh: () => void;
}

export const ModelSelect: React.FC<ModelSelectProps> = (props) => (
  <ModelPicker {...props} slotVariant placeholder="选择模型..." />
);
