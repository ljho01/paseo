import { QueryClient } from "@tanstack/react-query";
import { shareAnswers } from "./share-answers";

export const queryClient = new QueryClient({
  defaultOptions: {
    queries: {
      staleTime: Infinity,
      refetchOnMount: false,
      refetchOnReconnect: false,
      refetchOnWindowFocus: false,
      structuralSharing: shareAnswers,
    },
  },
});
