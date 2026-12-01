import { useNavigate } from "react-router-dom";
import { ArrowLeft } from "lucide-react";

interface BackButtonProps {
  to?: string;
  className?: string;
}

export function BackButton({ to = "/", className = "" }: BackButtonProps) {
  const navigate = useNavigate();

  const handleBack = () => {
    navigate(to);
  };

  return (
    <button
      onClick={handleBack}
      aria-label="Go back"
      className={`text-muted-foreground hover:text-foreground hover:bg-accent/60 transition-[transform,color,background-color,border-color] duration-150 ease-out hover:-translate-y-[1px] active:scale-[0.98] text-sm md:text-md border border-border rounded-md px-3 py-1.5 ${className}`}
    >
      <ArrowLeft className="w-4 h-4" />
    </button>
  );
}
